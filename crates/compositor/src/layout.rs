//! Pure tiling math with no Wayland types beyond geometry, so it is easy to test.

use smithay::utils::{Logical, Rectangle};

type Rect = Rectangle<i32, Logical>;

/// Master-stack layout: the first window takes the left half, the rest share the right.
pub fn master_stack(area: Rect, count: usize, gap: i32) -> Vec<Rect> {
    if count == 0 {
        return Vec::new();
    }
    let x = area.loc.x + gap;
    let y = area.loc.y + gap;
    let w = (area.size.w - 2 * gap).max(1);
    let h = (area.size.h - 2 * gap).max(1);

    if count == 1 {
        return vec![Rect::new((x, y).into(), (w, h).into())];
    }

    let master_w = ((w - gap) / 2).max(1);
    let stack_w = (w - gap - master_w).max(1);
    let stack_x = x + master_w + gap;
    let n = (count - 1) as i32;
    let usable_h = (h - gap * (n - 1)).max(n);

    let mut tiles = vec![Rect::new((x, y).into(), (master_w, h).into())];
    for i in 0..n {
        // Computing both edges this way spreads the rounding remainder evenly.
        let top = usable_h * i / n;
        let bottom = usable_h * (i + 1) / n;
        tiles.push(Rect::new(
            (stack_x, y + top + gap * i).into(),
            (stack_w, bottom - top).into(),
        ));
    }
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Rect {
        Rect::new((0, 0).into(), (1280, 800).into())
    }

    #[test]
    fn no_windows_no_tiles() {
        assert!(master_stack(screen(), 0, 8).is_empty());
    }

    #[test]
    fn single_window_fills_screen_minus_gap() {
        let tiles = master_stack(screen(), 1, 8);
        assert_eq!(tiles, vec![Rect::new((8, 8).into(), (1264, 784).into())]);
    }

    #[test]
    fn stack_stays_inside_screen_without_overlap() {
        let tiles = master_stack(screen(), 4, 8);
        assert_eq!(tiles.len(), 4);
        for (i, a) in tiles.iter().enumerate() {
            assert!(screen().contains_rect(*a));
            for b in &tiles[i + 1..] {
                assert!(!a.overlaps(*b));
            }
        }
        let last = tiles[3];
        assert_eq!(last.loc.y + last.size.h, 792);
    }
}
