//! The colors laid over the cells of the field: the grid, and where the unit can walk in
//! this turn (`decomp/battle_shading.md`).

use h4_formats::archive::Resources;
use h4_formats::table::Table;
use h4_rules::battlefield::BattlefieldGrid;
use macroquad::prelude::Color;

/// Where the unit can get in this turn (`17b9a0`): 5 of 15 parts of this blue.
pub const REACH: Color = Color::new(50. / 255., 50. / 255., 200. / 255., 5. / FULL_ALPHA);

/// The game counts the opacity in fifteenths.
const FULL_ALPHA: f32 = 15.;

/// The rows of the table in the order of the terrain types; the game has a tenth one, for
/// battles on a bridge.
const TERRAINS: [&str; 9] = ["water", "grass", "rough", "swamp", "volcanic", "snow", "sand", "dirt", "subterranean"];

/// The type in a cell's terrain; the bit above tells which of its two looks it has.
const TERRAIN_BITS: u8 = 0x1f;

/// The two colors of the grid on one terrain: of the cells whose row and column make an even
/// sum, and of the others. `None`: the ground stays as it is.
pub type GridColors = [Option<Color>; 2];

/// Read the colors for a field from `table.combat_grid_colors`.
pub fn grid_colors(res: &Resources, field: &BattlefieldGrid) -> Result<GridColors, String> {
    let data = res.read("table.combat_grid_colors.h4d").map_err(|e| e.to_string())?;
    let table = Table::read(&data, "combat_grid_colors").map_err(|e| e.to_string())?;
    // Rivers, lava and the like have no row and take the first one, as in the game (`1fed10`).
    let terrain = TERRAINS.get(usual_terrain(field)).unwrap_or(&TERRAINS[0]);
    let row = table.data_rows().iter().find(|row| row.first().is_some_and(|name| name == terrain));
    colors_of_row(row.ok_or(format!("combat_grid_colors has no {terrain}"))?)
}

/// The terrain that most of the field has. The game takes that of the map's tile the battle is
/// on, which the field doesn't keep; the field is made mostly of it.
fn usual_terrain(field: &BattlefieldGrid) -> usize {
    let mut counts = [0; TERRAIN_BITS as usize + 1];
    for x in 0..field.row_count() as i32 {
        let (start, end) = field.row_bounds(x).unwrap_or((0, 0));
        for cell in (start..end).filter_map(|y| field.cell(x, y)) {
            counts[usize::from(cell.surface.terrain & TERRAIN_BITS)] += 1;
        }
    }
    (0..counts.len()).max_by_key(|&terrain| counts[terrain]).unwrap_or(0)
}

/// A row: the terrain, the opacity, then for both kinds of cells whether they are left out,
/// red, green and blue.
fn colors_of_row(row: &[String]) -> Result<GridColors, String> {
    let number = |column: usize| -> Result<f32, String> {
        let text = row.get(column).ok_or("a short row in combat_grid_colors")?;
        text.trim().parse().map_err(|_| format!("{text:?} is not a number in combat_grid_colors"))
    };
    let alpha = number(1)? / FULL_ALPHA;
    let color = |start: usize| {
        if row.get(start).is_some_and(|text| text.eq_ignore_ascii_case("yes")) {
            return Ok(None);
        }
        let part = |i| number(start + i).map(|value| value / 255.);
        Ok::<_, String>(Some(Color::new(part(1)?, part(2)?, part(3)?, alpha)))
    };
    Ok([color(2)?, color(6)?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_rules::battlefield::CellSurface;

    fn row(text: &str) -> Vec<String> {
        text.split(' ').map(String::from).collect()
    }

    #[test]
    fn the_field_has_the_terrain_of_most_cells() {
        let mut field = BattlefieldGrid::standard(CellSurface { terrain: 5 | 0x20, flags: 0 });
        field.surface_mut(51, 51).unwrap().terrain = 9; // a river
        assert_eq!(usual_terrain(&field), 5);
    }

    #[test]
    fn a_row_gives_two_colors() {
        let [even, odd] = colors_of_row(&row("sand 3 No 0 0 0 No 255 255 255")).unwrap();
        assert_eq!(even, Some(Color::new(0., 0., 0., 0.2)));
        assert_eq!(odd, Some(Color::new(1., 1., 1., 0.2)));
        // one kind can be left out
        assert_eq!(colors_of_row(&row("grass 3 Yes 0 0 0 No 0 255 0")).unwrap(), [None, Some(Color::new(0., 1., 0., 0.2))]);
        assert!(colors_of_row(&row("grass 3 No 0")).is_err());
    }
}
