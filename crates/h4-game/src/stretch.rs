//! Making the game's windows longer. Its frames are painted for screens of three sizes; for
//! others we cut them where they are plain, move what is behind the cut, and fill the gap with
//! repeated strips of the same picture. Used by the frame of the map and by the town.

use h4_ui::{Layers, Screen};
use macroquad::prelude::{vec2, Rect};

/// From where to where, along one direction.
pub type Span = (f32, f32);

/// A place where a window is cut, and what the gap is filled with: strips of the picture, each
/// repeated for its part of the gap.
#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    pub at: f32,
    fill: Vec<(Span, f32)>,
}

impl Cut {
    pub fn new(at: f32, fill: &[(Span, f32)]) -> Cut {
        Cut { at, fill: fill.to_vec() }
    }

    /// How far everything behind it moves.
    pub fn gap(&self) -> f32 {
        self.fill.iter().map(|(_, length)| length).sum()
    }
}

/// A piece of a picture, along one direction: where it begins in the window the picture was
/// made for, how long it is, and where it goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub from: f32,
    pub length: f32,
    pub to: f32,
}

/// How far something that begins at `from` moves.
pub fn moved(from: f32, cuts: &[Cut]) -> f32 {
    cuts.iter().filter(|cut| cut.at <= from).map(Cut::gap).sum()
}

/// The pieces of a picture that lies at `span`. The cuts are in order.
pub fn pieces(span: Span, cuts: &[Cut]) -> Vec<Piece> {
    let (begin, end) = span;
    let (mut from, mut gap) = (begin, moved(begin, cuts));
    let mut pieces = Vec::new();
    for cut in cuts.iter().filter(|cut| begin < cut.at && cut.at < end) {
        pieces.push(Piece { from, length: cut.at - from, to: from + gap });
        from = cut.at;
        let mut at = cut.at + gap;
        for &((start, end), length) in &cut.fill {
            let stop = at + length;
            while at < stop {
                let length = (end - start).min(stop - at);
                pieces.push(Piece { from: start, length, to: at });
                at += length;
            }
        }
        gap += cut.gap();
    }
    pieces.push(Piece { from, length: end - from, to: from + gap });
    pieces
}

/// Draw a layer in pieces; `place` is where it lies in the window it was made for.
pub fn draw_pieces(layers: &Layers, screen: &Screen, name: &str, place: Rect, columns: &[Piece], rows: &[Piece]) {
    for (row, column) in rows.iter().flat_map(|row| columns.iter().map(move |column| (row, column))) {
        let part = Rect::new(column.from - place.x, row.from - place.y, column.length, row.length);
        layers.draw_part(screen, name, part, vec2(column.to, row.to));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_stays_moves_or_grows_in_the_middle() {
        let cuts = [Cut::new(60., &[((40., 60.), 50.)])];
        let whole = |from: f32, length: f32, to: f32| vec![Piece { from, length, to }];
        assert_eq!(pieces((0., 30.), &cuts), whole(0., 30., 0.));
        assert_eq!(pieces((70., 90.), &cuts), whole(70., 20., 120.));
        let grown = pieces((10., 100.), &cuts);
        // without a hole or an overlap, and as long as the picture and the gap together
        assert!(grown.windows(2).all(|p| p[0].to + p[0].length == p[1].to));
        assert_eq!(grown.iter().map(|p| p.length).sum::<f32>(), 90. + 50.);
        assert_eq!(grown[1..4].iter().map(|p| (p.from, p.length)).collect::<Vec<_>>(), [(40., 20.), (40., 20.), (40., 10.)]);
    }

    #[test]
    fn a_window_of_the_right_size_is_left_alone() {
        let same = pieces((10., 100.), &[Cut::new(60., &[((40., 60.), 0.)])]);
        assert!(same.iter().all(|p| p.from == p.to));
    }

    #[test]
    fn a_window_can_be_cut_twice() {
        let cuts = [Cut::new(20., &[((0., 10.), 15.)]), Cut::new(60., &[((40., 60.), 50.)])];
        let grown = pieces((0., 100.), &cuts);
        assert!(grown.windows(2).all(|p| p[0].to + p[0].length == p[1].to));
        assert_eq!(grown.last(), Some(&Piece { from: 60., length: 40., to: 125. }));
        assert_eq!([moved(10., &cuts), moved(30., &cuts), moved(60., &cuts)], [0., 15., 65.]);
        assert_eq!(pieces((30., 50.), &cuts), [Piece { from: 30., length: 20., to: 45. }]);
    }
}
