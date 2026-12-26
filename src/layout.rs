const GAP: i32 = 8;
pub const POPUP_SHADOW_INSET: i32 = 18;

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

    pub fn expand(self, inset: i32) -> Self {
        Self {
            left: self.left - inset,
            top: self.top - inset,
            right: self.right + inset,
            bottom: self.bottom + inset,
        }
    }

    pub fn shrink(self, inset: i32) -> Self {
        Self {
            left: self.left + inset,
            top: self.top + inset,
            right: self.right - inset,
            bottom: self.bottom - inset,
        }
    }
}

pub fn compute_popup_rect(
    anchor: Option<Bounds>,
    cursor: (i32, i32),
    work: Bounds,
    size: (i32, i32),
) -> Bounds {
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
    Bounds {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

pub fn grow_height_downward(current: Bounds, next_height: i32, work: Bounds) -> Bounds {
    if next_height <= current.height() {
        return current;
    }
    let min_top = work.top + 8;
    let top = current.top.max(min_top);
    let max_bottom = (work.bottom - 8).max(top + current.height());
    let bottom = (top + next_height).min(max_bottom);
    if bottom <= current.bottom && top == current.top {
        return current;
    }
    Bounds {
        left: current.left,
        top,
        right: current.right,
        bottom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_below_anchor_when_space_permits() {
        let work = Bounds {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let anchor = Bounds {
            left: 200,
            top: 100,
            right: 360,
            bottom: 124,
        };
        let out = compute_popup_rect(Some(anchor), (250, 110), work, (400, 180));
        assert_eq!(out.left, 200);
        assert_eq!(out.top, 124 + GAP);
    }

    #[test]
    fn flips_above_anchor_near_bottom_edge() {
        let work = Bounds {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let anchor = Bounds {
            left: 200,
            top: 960,
            right: 360,
            bottom: 984,
        };
        let out = compute_popup_rect(Some(anchor), (250, 970), work, (400, 180));
        assert_eq!(out.bottom, 960 - GAP);
    }

    #[test]
    fn clamps_horizontally_inside_work_area() {
        let work = Bounds {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        };
        let anchor = Bounds {
            left: 1180,
            top: 100,
            right: 1260,
            bottom: 120,
        };
        let out = compute_popup_rect(Some(anchor), (1200, 110), work, (400, 160));
        assert_eq!(out.right, 1280 - 8);
    }

    #[test]
    fn shadow_inset_roundtrip() {
        let card = Bounds {
            left: 100,
            top: 200,
            right: 520,
            bottom: 320,
        };
        let frame = card.expand(POPUP_SHADOW_INSET);
        assert_eq!(frame.left, 82);
        assert_eq!(frame.top, 182);
        assert_eq!(frame.width(), card.width() + POPUP_SHADOW_INSET * 2);
        assert_eq!(frame.height(), card.height() + POPUP_SHADOW_INSET * 2);
        assert_eq!(frame.shrink(POPUP_SHADOW_INSET), card);
    }

    #[test]
    fn grows_monotonically_downward_without_shifting_top() {
        let work = Bounds {
            left: 0,
            top: -1080,
            right: 1920,
            bottom: 0,
        };
        let cur = Bounds {
            left: 200,
            top: -200,
            right: 600,
            bottom: -104,
        };
        assert_eq!(grow_height_downward(cur, 80, work), cur);
        let grown = grow_height_downward(cur, 150, work);
        assert_eq!(grown.top, -200);
        assert_eq!(grown.bottom, -50);
        let clamped = grow_height_downward(cur, 400, work);
        assert_eq!(clamped.top, -200);
        assert_eq!(clamped.bottom, -8);
    }
}
