//! Packs the visible members of a group.
use crate::model::Group;

/// Top left position of each item, given their sizes in display order.
pub fn place(g: &Group, sizes: &[(i32, i32)]) -> Vec<(i32, i32)> {
    if sizes.is_empty() {
        return vec![];
    }
    let per_line = if g.wrap == 0 { sizes.len() } else { g.wrap as usize };
    // "along" runs with the line, "across" from line to line.
    let turn = |(w, h): (i32, i32)| if g.vertical { (h, w) } else { (w, h) };
    let lines: Vec<Vec<(i32, i32)>> =
        sizes.chunks(per_line).map(|l| l.iter().map(|s| turn(*s)).collect()).collect();
    let length = |l: &[(i32, i32)]| l.iter().map(|s| s.0).sum::<i32>() + g.gap * (l.len() as i32 - 1);
    let depth = |l: &[(i32, i32)]| l.iter().map(|s| s.1).max().unwrap_or(0);
    let total = lines.iter().map(|l| depth(l)).sum::<i32>() + g.gap * (lines.len() as i32 - 1);

    let (anchor_along, anchor_across) = turn((g.x, g.y));
    let mut across = if g.centered { anchor_across - total / 2 } else { anchor_across };
    let mut out = vec![];
    for l in &lines {
        let d = depth(l);
        let mut along = if g.centered { anchor_along - length(l) / 2 } else { anchor_along };
        for (len, dep) in l {
            out.push(turn((along, across + (d - dep) / 2)));
            along += len + g.gap;
        }
        across += d + g.gap;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centered_row_stays_centered_when_items_leave() {
        let g = Group { x: 100, y: 50, gap: 10, ..Default::default() };
        assert_eq!(place(&g, &[(40, 40), (40, 40)]), [(55, 30), (105, 30)]);
        assert_eq!(place(&g, &[(40, 40)]), [(80, 30)]);
        assert!(place(&g, &[]).is_empty());
    }

    #[test]
    fn column_from_corner_with_wrap() {
        let g = Group { centered: false, vertical: true, wrap: 2, gap: 5, ..Default::default() };
        assert_eq!(place(&g, &[(10, 20), (10, 20), (10, 20)]), [(0, 0), (0, 25), (15, 0)]);
    }
}
