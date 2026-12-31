//! `.h4r` resource archives.
//!
//! Layout: `"H4R\x05"`, u32 directory offset, gzip blobs. The directory is a u32 count, then
//! per entry u32 offset, compressed size, size, time; three u16-prefixed strings (name, source
//! path, alias); u32 type. An entry with an alias has no data and points at another name.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::reader::{bad, gunzip, Reader};
use crate::Result;

/// Archives in the order heroes4.exe opens them (observed with lsof); the first hit wins.
pub const LOAD_ORDER: &[&str] = &[
    "x2_override.h4r",
    "updates.h4r",
    "text.h4r",
    "music.h4r",
    "movies.h4r",
    "x2.h4r",
    "storm.h4r",
    "heroes4.h4r",
];

/// How many aliases may follow one another. The longest chain in the game's archives has 8
/// (the sound of a creature bank); a longer one than this can only be a loop.
const MAX_ALIASES: usize = 64;

/// The largest unpacked entry we accept; the largest one of the game takes 14 MB.
const MAX_UNPACKED: usize = 256 << 20;

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub offset: u32,
    pub compressed_size: u32,
    pub size: u32,
    pub alias: Option<String>,
    pub kind: u32,
}

/// One archive. Only the directory is kept in memory; blobs are read on demand.
pub struct Archive {
    pub path: PathBuf,
    pub entries: Vec<Entry>,
    file: Mutex<File>,
}

impl Archive {
    pub fn open(path: impl AsRef<Path>) -> Result<Archive> {
        let path = path.as_ref().to_path_buf();
        let mut file = File::open(&path)?;
        let mut head = [0u8; 8];
        file.read_exact(&mut head)?;
        if &head[..4] != b"H4R\x05" {
            return bad(format!("{} is not an .h4r archive", path.display()));
        }
        let dir_offset = u32::from_le_bytes(head[4..8].try_into().expect("a 4-byte slice")) as u64;
        let mut dir = Vec::new();
        file.seek(SeekFrom::Start(dir_offset))?;
        file.read_to_end(&mut dir)?;

        let entries = read_directory(&dir)?;
        // A bad offset or size would otherwise make `read` allocate gigabytes or fail later
        // with a confusing I/O error; better to reject the archive up front.
        let file_size = file.metadata()?.len();
        let past_end = |e: &&Entry| e.alias.is_none() && e.offset as u64 + e.compressed_size as u64 > file_size;
        if let Some(e) = entries.iter().find(past_end) {
            return bad(format!("{}: entry {:?} lies past the end of the file", path.display(), e.name));
        }
        Ok(Archive { path, entries, file: Mutex::new(file) })
    }

    /// Read and decompress one entry's data.
    pub fn read(&self, e: &Entry) -> Result<Vec<u8>> {
        let mut blob = vec![0u8; e.compressed_size as usize];
        {
            // The lock only fails if another thread panicked while holding it; then the file
            // position is unknown and stopping is the right thing.
            let mut f = self.file.lock().expect("another thread panicked while reading the archive");
            f.seek(SeekFrom::Start(e.offset as u64))?;
            f.read_exact(&mut blob)?;
        }
        // The directory gives the unpacked size, and it is right for all 17 thousand packed
        // entries of the installation. A corrupt one doesn't get to ask for gigabytes.
        gunzip(&blob, (e.size as usize).min(MAX_UNPACKED))
    }
}

/// Smallest possible directory entry: four u32s, three empty strings, the type.
const MIN_ENTRY_SIZE: usize = 4 * 4 + 3 * 2 + 4;

/// Parse an archive's directory (the bytes from the directory offset to the end of the file).
pub fn read_directory(dir: &[u8]) -> Result<Vec<Entry>> {
    let mut r = Reader::new(dir);
    let count = r.u32()? as usize;
    // Don't trust the count for the allocation: a corrupt one could ask for billions.
    if count > r.remaining() / MIN_ENTRY_SIZE {
        return bad(format!("directory claims {count} entries but has only {} bytes", r.remaining()));
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let offset = r.u32()?;
        let compressed_size = r.u32()?;
        let size = r.u32()?;
        let _time = r.u32()?;
        let name = r.str16()?;
        let _source_path = r.str16()?;
        let alias = r.str16()?;
        let kind = r.u32()?;
        entries.push(Entry {
            name,
            offset,
            compressed_size,
            size,
            alias: (!alias.is_empty()).then_some(alias),
            kind,
        });
    }
    Ok(entries)
}

/// All archives of a game install, looked up by name (case-insensitive) in load order.
pub struct Resources {
    pub archives: Vec<Archive>,
    index: HashMap<String, (usize, usize)>,
}

impl Resources {
    /// Open every archive of [`LOAD_ORDER`] that exists in `data_dir`.
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Resources> {
        let dir = data_dir.as_ref();
        let mut archives = Vec::new();
        for name in LOAD_ORDER {
            let p = dir.join(name);
            if p.exists() {
                archives.push(Archive::open(p)?);
            }
        }
        if archives.is_empty() {
            return bad(format!("no .h4r archives in {}", dir.display()));
        }
        let mut index = HashMap::new();
        for (ai, a) in archives.iter().enumerate() {
            for (ei, e) in a.entries.iter().enumerate() {
                index.entry(e.name.to_lowercase()).or_insert((ai, ei));
            }
        }
        Ok(Resources { archives, index })
    }

    /// Every visible resource name (after priority), in no particular order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.index.values().map(|&(a, e)| self.archives[a].entries[e].name.as_str())
    }

    pub fn entry(&self, name: &str) -> Option<&Entry> {
        self.index.get(&name.to_lowercase()).map(|&(a, e)| &self.archives[a].entries[e])
    }

    /// Read a resource, following aliases.
    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        let mut name = name.to_lowercase();
        for _ in 0..MAX_ALIASES {
            let Some(&(a, e)) = self.index.get(&name) else {
                return bad(format!("no resource {name}"));
            };
            let entry = &self.archives[a].entries[e];
            match &entry.alias {
                Some(target) => name = target.to_lowercase(),
                None => return self.archives[a].read(entry),
            }
        }
        bad(format!("alias loop at {name}"))
    }
}

/// Game data folder: `arg` if given, else `$H4_DATA`, else the Sikarugir wrapper's copy.
pub fn data_dir(arg: Option<String>) -> PathBuf {
    if let Some(a) = arg.or_else(|| std::env::var("H4_DATA").ok()) {
        return PathBuf::from(a);
    }
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join(
        "Applications/Sikarugir/heroes4.app/Contents/SharedSupport/prefix/drive_c/\
         Program Files (x86)/Heroes of Might and Magic IV/data",
    )
}
