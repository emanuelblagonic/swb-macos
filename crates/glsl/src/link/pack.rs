//! The packing algorithm of GLSL ES 3.00 chapter 11
//! (<https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>):
//! the varyings and, as WebGL 1 §6.26 does, the uniforms of a stage are
//! packed into a grid of rows of 4 components.

/// One variable (or struct member) to pack into the grid of GLSL §11.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Item {
    /// The packing order of §11: 0 mat4, 1 mat2, 2 vec4, 3 mat3, 4 vec3,
    /// 5 vec2, 6 float.
    pub(crate) class: u8,
    /// The columns of one element.
    pub(crate) width: usize,
    /// The rows of one element.
    pub(crate) height: usize,
    /// Array elements (1 for a variable that is not an array).
    pub(crate) size: usize,
    pub(crate) flat: bool,
    /// The variable that the item belongs to, for the error.
    pub(crate) var: u32,
}

impl Item {
    /// The cells of the grid that the item takes: no grid with fewer free
    /// cells holds it.
    pub(crate) fn cells(&self) -> u64 {
        let cells = self.width.saturating_mul(self.height);
        u64::try_from(cells.saturating_mul(self.size)).unwrap_or(u64::MAX)
    }
}

/// The item of a numeric type of `cols` columns and `rows` rows (§11: a
/// non-square matrix takes the space of the square one of its larger
/// side; a mat2 takes two whole rows).
pub(crate) fn item(cols: u8, rows: u8, size: u64, flat: bool, var: u32) -> Item {
    let (class, width, height) = if cols > 1 {
        match cols.max(rows) {
            2 => (1, 4, 2),
            3 => (3, 3, 3),
            _ => (0, 4, 4),
        }
    } else {
        match rows {
            4 => (2, 4, 1),
            3 => (4, 3, 1),
            2 => (5, 2, 1),
            _ => (6, 1, 1),
        }
    };
    Item {
        class,
        width,
        height,
        size: usize::try_from(size).unwrap_or(usize::MAX),
        flat,
        var,
    }
}

/// The packing algorithm of GLSL ES 3.00 chapter 11 on a grid of `rows`
/// rows of 4 columns. `Err` holds the variable of the first item that does
/// not fit.
pub(crate) fn pack(items: &mut [Item], rows: usize) -> Result<(), u32> {
    // Order: by class, flat before smooth, larger arrays first, then in
    // declaration order (the sort is stable).
    items.sort_by_key(|i| (i.class, !i.flat, std::cmp::Reverse(i.size)));
    let mut grid = Grid {
        used: vec![[false; 4]; rows],
        flat: vec![None; rows],
    };
    let mut next_row = 0usize;
    let mut switched = false;
    for it in items.iter() {
        let h = it.height.saturating_mul(it.size);
        if h > rows {
            return Err(it.var);
        }
        if it.class < 6 {
            if !switched && next_row + h <= rows && grid.fits(next_row, h, 0, it.width, it.flat) {
                grid.put(next_row, h, 0, it.width, it.flat);
                next_row += h;
                continue;
            }
            if it.class != 5 {
                return Err(it.var);
            }
            // vec2 without spare rows: the highest rows and the lowest
            // column where it fits (§11).
            switched = true;
            if next_row + h <= rows && grid.fits(next_row, h, 0, 2, it.flat) {
                grid.put(next_row, h, 0, 2, it.flat);
                next_row += h;
                continue;
            }
            let spot = (0..=rows - h).rev().find_map(|r| {
                [0, 2]
                    .into_iter()
                    .find(|&c| grid.fits(r, h, c, 2, it.flat))
                    .map(|c| (r, c))
            });
            match spot {
                Some((r, c)) => grid.put(r, h, c, 2, it.flat),
                None => return Err(it.var),
            }
            continue;
        }
        // Floats: the column that leaves the least space, at its lowest
        // free rows.
        let mut best: Option<(usize, usize, usize)> = None; // (leftover, column, row)
        for c in 0..4 {
            let free = grid.used.iter().filter(|r| !r[c]).count();
            if free < h {
                continue;
            }
            let Some(r) = (0..=rows - h).find(|&r| grid.fits(r, h, c, 1, it.flat)) else {
                continue;
            };
            let leftover = free - h;
            if best.is_none_or(|b| leftover < b.0) {
                best = Some((leftover, c, r));
            }
        }
        match best {
            Some((_, c, r)) => grid.put(r, h, c, 1, it.flat),
            None => return Err(it.var),
        }
    }
    Ok(())
}

/// The registers of §11.
struct Grid {
    used: Vec<[bool; 4]>,
    /// Whether a row holds flat values (`Some(true)`), smooth ones, or none.
    flat: Vec<Option<bool>>,
}

impl Grid {
    fn fits(&self, row: usize, h: usize, col: usize, w: usize, flat: bool) -> bool {
        (row..row + h).all(|r| {
            self.flat
                .get(r)
                .is_some_and(|f| f.is_none_or(|f| f == flat))
                && (col..col + w).all(|c| self.used.get(r).is_some_and(|x| !x[c]))
        })
    }

    fn put(&mut self, row: usize, h: usize, col: usize, w: usize, flat: bool) {
        for r in row..row + h {
            if let Some(x) = self.used.get_mut(r) {
                for cell in x.iter_mut().skip(col).take(w) {
                    *cell = true;
                }
            }
            if let Some(f) = self.flat.get_mut(r) {
                *f = Some(flat);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(cols: u8, rows: u8, size: u64, var: u32) -> Item {
        item(cols, rows, size, false, var)
    }

    /// The example of GLSL ES 3.00 chapter 11 fits a 16-row grid.
    #[test]
    fn the_example_of_chapter_11() {
        let mut items = vec![
            it(1, 4, 1, 0), // vec4 a
            it(3, 3, 1, 1), // mat3 b
            it(2, 3, 1, 2), // mat2x3 c
            it(1, 2, 6, 3), // vec2 d[6]
            it(1, 2, 4, 4), // vec2 e[4]
            it(1, 2, 1, 5), // vec2 f
            it(1, 1, 3, 6), // float g[3]
            it(1, 1, 2, 7), // float h[2]
            it(1, 1, 1, 8), // float i
        ];
        assert_eq!(pack(&mut items, 16), Ok(()));
        // With a mat4 more, the vec2 array d no longer fits.
        let mut more = items.clone();
        more.push(it(4, 4, 1, 9));
        assert_eq!(pack(&mut more, 16), Err(3));
    }

    #[test]
    fn limits_of_the_grid() {
        // float[16] takes one column; float[17] never fits.
        assert_eq!(pack(&mut [it(1, 1, 16, 0)], 16), Ok(()));
        assert_eq!(pack(&mut [it(1, 1, 17, 0)], 16), Err(0));
        // 16 vec4 fit, a 17th does not.
        let mut v: Vec<Item> = (0..17).map(|i| it(1, 4, 1, i)).collect();
        assert_eq!(pack(&mut v, 16), Err(16));
        // 64 floats fit in 16 rows of 4 columns.
        let mut f: Vec<Item> = (0..64).map(|i| it(1, 1, 1, i)).collect();
        assert_eq!(pack(&mut f, 16), Ok(()));
        f.push(it(1, 1, 1, 64));
        assert!(pack(&mut f, 16).is_err());
        // mat4[4] fills the grid.
        assert_eq!(pack(&mut [it(4, 4, 4, 0)], 16), Ok(()));
        assert!(pack(&mut [it(4, 4, 4, 0), it(1, 1, 1, 1)], 16).is_err());
    }

    #[test]
    fn flat_and_smooth_rows_do_not_mix() {
        // A flat vec3 and a smooth float: the float cannot use the row of
        // the vec3, so 2 rows are needed.
        let flat = Item {
            flat: true,
            ..it(1, 3, 1, 0)
        };
        assert_eq!(pack(&mut [flat, it(1, 1, 1, 1)], 2), Ok(()));
        assert!(pack(&mut [flat, it(1, 1, 1, 1)], 1).is_err());
    }
}
