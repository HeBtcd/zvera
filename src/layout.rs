const GAP: i32 = 8;
pub const POPUP_SHADOW_INSET: i32 = 44;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Bounds {
    pub fn width(self) -> i32 {
        self.right - self.left
    }
    pub fn height(self) -> i32 {
        self.bottom - self.top
    }
    pub fn expand(self, i: i32) -> Self {
        Self { left: self.left - i, top: self.top - i, right: self.right + i, bottom: self.bottom + i }
    }
    #[allow(dead_code)]
    pub fn shrink(self, i: i32) -> Self {
        self.expand(-i)
    }
    pub fn to_physical(self, scale: f32) -> PhysicalBounds {
        let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        PhysicalBounds {
            left: (self.left as f32 * s).round() as i32,
            top: (self.top as f32 * s).round() as i32,
            right: (self.right as f32 * s).round() as i32,
            bottom: (self.bottom as f32 * s).round() as i32,
        }
    }
}

pub fn compute_popup_rect(anchor: Option<Bounds>, cursor: (i32, i32), work: Bounds, size: (i32, i32)) -> Bounds {
    let w = size.0.min((work.width() - 16).max(160));
    let h = size.1.min((work.height() - 16).max(88));
    let (base_x, top_ref, bottom_ref) = match anchor {
        Some(r) => (r.left, r.top, r.bottom),
        None => (cursor.0, cursor.1 - 12, cursor.1 + 14),
    };
    let y = if bottom_ref + GAP + h <= work.bottom - 8 {
        bottom_ref + GAP
    } else if top_ref - GAP - h >= work.top + 8 {
        top_ref - GAP - h
    } else {
        (work.bottom - 8 - h).max(work.top + 8)
    };
    let x = base_x.clamp(work.left + 8, (work.right - 8 - w).max(work.left + 8));
    Bounds { left: x, top: y, right: x + w, bottom: y + h }
}

pub fn grow_height_downward(cur: Bounds, next_h: i32, work: Bounds) -> Bounds {
    if next_h <= cur.height() {
        return cur;
    }
    let top = cur.top.max(work.top + 8);
    let bottom = (top + next_h).min((work.bottom - 8).max(top + cur.height()));
    Bounds { left: cur.left, top, right: cur.right, bottom }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_placement_and_growth() {
        let work = Bounds { left: 0, top: 0, right: 1280, bottom: 720 };
        let a = Bounds { left: 200, top: 100, right: 360, bottom: 124 };
        assert_eq!(compute_popup_rect(Some(a), (0, 0), work, (400, 180)).top, 124 + GAP);
        let low = Bounds { left: 200, top: 640, right: 360, bottom: 660 };
        assert_eq!(compute_popup_rect(Some(low), (0, 0), work, (400, 180)).bottom, 640 - GAP);
        let edge = Bounds { left: 1180, top: 100, right: 1260, bottom: 120 };
        assert_eq!(compute_popup_rect(Some(edge), (0, 0), work, (400, 160)).right, 1272);
        let card = Bounds { left: 100, top: 200, right: 520, bottom: 320 };
        assert_eq!(card.expand(POPUP_SHADOW_INSET).shrink(POPUP_SHADOW_INSET), card);
        let cur = Bounds { left: 200, top: 100, right: 600, bottom: 196 };
        assert_eq!(grow_height_downward(cur, 80, work), cur);
        assert_eq!(grow_height_downward(cur, 150, work).bottom, 250);
    }

    #[test]
    fn converts_logical_bounds_to_physical() {
        let b = Bounds { left: 100, top: 201, right: 520, bottom: 300 };
        assert_eq!(
            b.to_physical(1.5),
            PhysicalBounds { left: 150, top: 302, right: 780, bottom: 450 }
        );
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(
                b.to_physical(bad),
                PhysicalBounds { left: 100, top: 201, right: 520, bottom: 300 }
            );
        }
    }
}
