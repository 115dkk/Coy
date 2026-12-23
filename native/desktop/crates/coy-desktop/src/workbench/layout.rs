//! Where the side panel, the conversation and the work pane stand in the window, decided from its width alone: what a person set gives
//! way before anything gets too narrow to be used, and nothing of it is written down.

/// The activity rail.
pub const RAIL: f32 = 48.0;
/// The side panel, by itself (`DESKTOP_SIDEBAR_DEFAULT_WIDTH`), and as far as its edge can be drawn.
pub const SIDE: f32 = 280.0;
pub const SIDE_LEAST: f32 = 220.0;
pub const SIDE_MOST: f32 = 480.0;
/// The conversation is never narrower.
pub const CONVERSATION_LEAST: f32 = 420.0;
/// What is left beside it in the narrowest window that shows both.
pub const PANE_LEAST: f32 = PANE_BESIDE_FROM - RAIL - SIDE_LEAST - CONVERSATION_LEAST;
/// The narrowest window with the pane beside the conversation, and the narrowest with the side panel beside it.
const PANE_BESIDE_FROM: f32 = 960.0;
const SIDE_BESIDE_FROM: f32 = 720.0;
/// The share of the pane when the person has not drawn its edge.
pub const HALF: f32 = 0.5;

/// What is to be shown and how wide the person wants it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wanted {
    pub window: f32,
    pub side: Option<f32>,
    /// The share of the room beside the side panel, and whether the pane takes all of it.
    pub pane: Option<f32>,
    pub wide: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stands {
    Beside(f32),
    /// Over the conversation.
    Over(f32),
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub side: Stands,
    pub pane: Stands,
    /// The conversation can be seen, at least in part.
    pub conversation: bool,
}

impl Layout {
    pub fn of(wanted: Wanted) -> Layout {
        let Wanted { window, side, pane, wide } = wanted;
        let room = (window - RAIL).max(0.);
        let beside = window >= PANE_BESIDE_FROM && !wide;
        let least = CONVERSATION_LEAST + if pane.is_some() && beside { PANE_LEAST } else { 0. };
        let side = side.map(|side| side.clamp(SIDE_LEAST, SIDE_MOST));
        let side = match side {
            None => Stands::Not,
            Some(side) if !is_narrow(window) => Stands::Beside(side.min(room - least).max(SIDE_LEAST)),
            Some(side) => Stands::Over(side.min(room)),
        };
        let left = room - if let Stands::Beside(side) = side { side } else { 0. };
        let pane = match pane {
            None => Stands::Not,
            Some(_) if !beside => Stands::Over(left),
            Some(share) => Stands::Beside((left * share).clamp(PANE_LEAST, left - CONVERSATION_LEAST).round()),
        };
        Layout { side, pane, conversation: !matches!(pane, Stands::Over(_)) }
    }
}

/// Whether the side panel lies over the conversation.
pub fn is_narrow(window: f32) -> bool {
    window < SIDE_BESIDE_FROM
}

/// The width of the side panel whose edge is drawn to `x`.
pub fn side_at(x: f32) -> f32 {
    (x - RAIL).clamp(SIDE_LEAST, SIDE_MOST).round()
}

/// The share of the pane whose edge is drawn to `x`, in a window with the side panel `side` wide.
pub fn share_at(x: f32, window: f32, side: f32) -> f32 {
    let left = window - RAIL - side;
    ((window - x).clamp(PANE_LEAST, (left - CONVERSATION_LEAST).max(PANE_LEAST)) / left).clamp(0., 1.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(window: f32, side: Option<f32>, pane: Option<f32>) -> Layout {
        Layout::of(Wanted { window, side, pane, wide: false })
    }

    #[test]
    fn nothing_is_too_narrow_to_be_used_at_any_width() {
        for window in 480..2600 {
            let window = window as f32;
            for (side, share) in [(SIDE_LEAST, 0.05), (SIDE, HALF), (SIDE_MOST, 0.95)] {
                let layout = at(window, Some(side), Some(share));
                let taken = |stands| if let Stands::Beside(width) = stands { width } else { 0. };
                let conversation = window - RAIL - taken(layout.side) - taken(layout.pane);
                if window >= PANE_BESIDE_FROM {
                    assert!(matches!(layout.pane, Stands::Beside(pane) if pane >= PANE_LEAST), "{window} {layout:?}");
                    assert!(conversation >= CONVERSATION_LEAST, "{window} {layout:?}");
                } else {
                    assert_eq!((layout.pane, layout.conversation), (Stands::Over(conversation), false), "{window}");
                }
                assert_eq!(matches!(layout.side, Stands::Beside(_)), window >= SIDE_BESIDE_FROM, "{window}");
            }
        }
    }

    #[test]
    fn the_pane_takes_half_until_its_edge_is_drawn() {
        assert_eq!(at(1440., Some(SIDE), Some(HALF)), Layout { side: Stands::Beside(280.), pane: Stands::Beside(556.), conversation: true });
        assert_eq!(at(1440., None, Some(HALF)).pane, Stands::Beside(696.));
        assert_eq!(at(1440., Some(SIDE), None), Layout { side: Stands::Beside(280.), pane: Stands::Not, conversation: true });
        // The side panel gives way first, and gets its width back in a wider window.
        assert_eq!(at(1024., Some(SIDE), Some(HALF)), Layout { side: Stands::Beside(280.), pane: Stands::Beside(276.), conversation: true });
        assert_eq!(at(960., Some(SIDE), Some(HALF)).side, Stands::Beside(SIDE_LEAST));
        assert_eq!(at(700., Some(SIDE), None).side, Stands::Over(SIDE));
    }

    #[test]
    fn a_wide_pane_leaves_the_side_panel_where_it_is() {
        let wide = Layout::of(Wanted { window: 1440., side: Some(SIDE), pane: Some(HALF), wide: true });
        assert_eq!(wide, Layout { side: Stands::Beside(280.), pane: Stands::Over(1112.), conversation: false });
    }

    #[test]
    fn an_edge_stays_under_the_pointer() {
        let window = 1440.;
        assert_eq!(side_at(400.), 352.);
        assert_eq!((side_at(0.), side_at(900.)), (SIDE_LEAST, SIDE_MOST));
        for x in [760., 900., 1100.] {
            let share = share_at(x, window, SIDE);
            assert_eq!(at(window, Some(SIDE), Some(share)).pane, Stands::Beside(window - x), "drawn to {x}");
        }
        assert_eq!(at(window, Some(SIDE), Some(share_at(100., window, SIDE))).pane, Stands::Beside(1112. - CONVERSATION_LEAST));
        assert_eq!(at(window, Some(SIDE), Some(share_at(1439., window, SIDE))).pane, Stands::Beside(PANE_LEAST));
    }
}
