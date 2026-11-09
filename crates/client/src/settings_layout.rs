//! SET-UI: the geometry and the scrolling of the settings screen (`settings_screens.rs`), as plain numbers: where the tabs, the search box, the
//! list and the buttons are; how tall a row is with its wrapped description; how far the list scrolls. No drawing and no font: the text width
//! is a closure, so the tests drive it with a fixed width per character.
//!
//! The list is a column of entries: a header (the category, yellow) or a row (the control on the left, about 40 % of the width, the description
//! to its right, wrapped, a cost tag in front of its first line). Entries are placed from the top of the list at scroll 0.

/// Height of a header entry (its text sits 8 px from the top).
pub const HEADER_H: i32 = 22;
/// Height of a button.
pub const CONTROL_H: i32 = 20;
/// Height of a line of the description.
pub const LINE_H: i32 = 10;
/// Space under a row.
pub const ROW_GAP: i32 = 6;
/// The width of a control (vanilla's option button; the labels are checked to fit 148 px).
pub const CONTROL_W: i32 = 150;
/// The gap between the control and its description.
pub const COLUMN_GAP: i32 = 10;
/// The least width the description gets before the control gives way.
const MIN_DESC_W: i32 = 90;
/// How much of the window width the content takes at most.
const MAX_CONTENT_W: i32 = 520;

/// `(x, y, width)` of a bottom row button.
pub type Rect = (i32, i32, i32);

/// The places of the screen's parts, in GUI pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub width: i32,
    pub height: i32,
    /// The tab row: top, height.
    pub tabs_y: i32,
    pub tabs_h: i32,
    /// The search box: x, y, width, height.
    pub search: (i32, i32, i32, i32),
    /// The list's viewport: from `list_top` down to (not including) `list_bottom`.
    pub list_top: i32,
    pub list_bottom: i32,
    /// The left edge of the controls and of the headers, and the width of a control.
    pub ctrl_x: i32,
    pub ctrl_w: i32,
    /// The left edge and width of a description.
    pub desc_x: i32,
    pub desc_w: i32,
    /// The scrollbar's left edge (6 px wide).
    pub bar_x: i32,
    /// The top of the bottom row of buttons.
    pub bottom_y: i32,
}

/// The geometry for a window of `width` x `height` GUI pixels (320 x 240 is the least).
pub fn geometry(width: i32, height: i32) -> Geometry {
    let content_w = (width - 36).clamp(160, MAX_CONTENT_W);
    // the control takes 40 % of the content, between 110 and 150 px
    let ctrl_w = (content_w * 2 / 5).clamp(110, CONTROL_W);
    let ctrl_x = (width - content_w) / 2;
    let desc_x = ctrl_x + ctrl_w + COLUMN_GAP;
    let desc_w = (ctrl_x + content_w - desc_x).max(MIN_DESC_W);
    let bottom_y = height - 26;
    let search_w = (content_w).min(240);
    Geometry {
        width,
        height,
        tabs_y: 17,
        tabs_h: 18,
        search: ((width - search_w) / 2, 39, search_w, 14),
        list_top: 58,
        // room for two status lines above the bottom row
        list_bottom: bottom_y - 26,
        ctrl_x,
        ctrl_w,
        desc_x,
        desc_w,
        bar_x: width - 10,
        bottom_y,
    }
}

impl Geometry {
    /// The height of the viewport.
    pub fn view_h(&self) -> i32 {
        self.list_bottom - self.list_top
    }

    /// The rectangle of tab `i` of `n`: the tabs share the content width, 2 px apart.
    pub fn tab(&self, i: usize, n: usize) -> (i32, i32, i32, i32) {
        let total = self.width - 2 * self.ctrl_x.clamp(4, 8);
        let left = (self.width - total) / 2;
        let w = (total - 2 * (n as i32 - 1)) / n as i32;
        (left + i as i32 * (w + 2), self.tabs_y, w, self.tabs_h)
    }

    /// Defaults, the page's own button (Advanced on Performance, Performance on Advanced) and Done of a bottom row of three, `(x, y, width)` each: the same 310 px
    /// as the row of two, in thirds.
    pub fn bottom_row3(&self) -> [Rect; 3] {
        let left = self.width / 2 - 155;
        [(left, self.bottom_y, 100), (left + 105, self.bottom_y, 100), (left + 210, self.bottom_y, 100)]
    }

    /// Defaults (left) and Done (right) of the bottom row, `(x, y, width)` each.
    pub fn bottom_row(&self, defaults: bool) -> (Option<Rect>, Rect) {
        if defaults {
            (Some((self.width / 2 - 155, self.bottom_y, 150)), (self.width / 2 + 5, self.bottom_y, 150))
        } else {
            (None, (self.width / 2 - 100, self.bottom_y, 200))
        }
    }
}

/// What a row shows beside its control.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowText {
    /// The description (the registry's hint, and a note when the row is greyed).
    pub desc: String,
    /// The cost tag in front of the first line (its text; the screen colours it).
    pub tag: Option<&'static str>,
}

/// A section of the list: a header and its rows.
#[derive(Clone, Debug)]
pub struct Section {
    pub header: String,
    pub rows: Vec<RowText>,
}

/// What an entry is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Header(String),
    /// The k-th row of all the sections (the order the sections give them).
    Row(usize),
}

/// One placed entry; `y` counts from the top of the list at scroll 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub kind: Kind,
    pub y: i32,
    pub h: i32,
    /// The wrapped description (rows only); the first line starts after the tag.
    pub lines: Vec<String>,
    /// The width of the tag and the space after it (0: no tag).
    pub tag_w: i32,
}

impl Placed {
    /// The top of the button inside a row: centred in the row's height.
    pub fn control_y(&self) -> i32 {
        self.y + (self.h - ROW_GAP - CONTROL_H) / 2
    }

    /// The top of the first line of the description: the block of lines is centred in the row's height.
    pub fn text_y(&self) -> i32 {
        self.y + (self.h - ROW_GAP - LINE_H * self.lines.len() as i32) / 2 + 1
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Layout {
    pub entries: Vec<Placed>,
    pub content_h: i32,
}

/// `text` wrapped to lines: the first at most `first_w` wide, the others `w`. Words are not split; a word wider than its line stands alone. The
/// text always gives at least one line.
pub fn wrap(text: &str, first_w: i32, w: i32, measure: &dyn Fn(&str) -> i32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        let limit = if lines.is_empty() { first_w } else { w };
        if measure(&candidate) > limit && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = candidate;
        }
    }
    lines.push(line);
    lines
}

/// Places the sections: every header and every row, top to bottom. A section without rows gets no header.
pub fn build(g: &Geometry, sections: &[Section], measure: &dyn Fn(&str) -> i32) -> Layout {
    let mut entries = Vec::new();
    let (mut y, mut k) = (0, 0);
    for sec in sections.iter().filter(|s| !s.rows.is_empty()) {
        entries.push(Placed { kind: Kind::Header(sec.header.clone()), y, h: HEADER_H, lines: Vec::new(), tag_w: 0 });
        y += HEADER_H;
        for row in &sec.rows {
            let tag_w = row.tag.map_or(0, |t| measure(t) + measure(" "));
            let lines = wrap(&row.desc, g.desc_w - tag_w, g.desc_w, measure);
            let h = (CONTROL_H).max(LINE_H * lines.len() as i32) + ROW_GAP;
            entries.push(Placed { kind: Kind::Row(k), y, h, lines, tag_w });
            y += h;
            k += 1;
        }
    }
    Layout { entries, content_h: y }
}

impl Layout {
    /// The entry of row `k`.
    pub fn row(&self, k: usize) -> Option<&Placed> {
        self.entries.iter().find(|e| e.kind == Kind::Row(k))
    }

    /// The top of the header named `header`.
    pub fn header_y(&self, header: &str) -> Option<i32> {
        self.entries.iter().find(|e| matches!(&e.kind, Kind::Header(h) if h == header)).map(|e| e.y)
    }

    /// The entries that show in a viewport of height `view_h` scrolled by `scroll` (any part of them).
    pub fn visible(&self, scroll: i32, view_h: i32) -> impl Iterator<Item = &Placed> {
        self.entries.iter().filter(move |e| e.y + e.h > scroll && e.y < scroll + view_h)
    }
}

/// The furthest the list scrolls: what does not fit the viewport.
pub fn max_scroll(content_h: i32, view_h: i32) -> i32 {
    (content_h - view_h).max(0)
}

/// `scroll` kept inside `0..=max_scroll`.
pub fn clamp_scroll(scroll: f32, content_h: i32, view_h: i32) -> f32 {
    scroll.clamp(0.0, max_scroll(content_h, view_h) as f32)
}

/// The scrollbar's thumb: `(top, height)` inside a track from `track_top` of height `track_h`, or none when everything fits. The thumb is as tall
/// as the share of the content the viewport shows, at least 16 px.
pub fn thumb(content_h: i32, view_h: i32, scroll: f32, track_top: i32, track_h: i32) -> Option<(i32, i32)> {
    let max = max_scroll(content_h, view_h);
    if max == 0 || track_h <= 0 {
        return None;
    }
    let h = ((track_h as i64 * view_h as i64 / content_h as i64) as i32).clamp(16.min(track_h), track_h);
    let top = track_top + ((track_h - h) as f32 * (scroll / max as f32)) as i32;
    Some((top, h))
}

/// The scroll that puts the thumb's top at `thumb_top` (the inverse of [`thumb`]).
pub fn scroll_for_thumb(thumb_top: i32, content_h: i32, view_h: i32, track_top: i32, track_h: i32) -> f32 {
    let max = max_scroll(content_h, view_h);
    let Some((_, h)) = thumb(content_h, view_h, 0.0, track_top, track_h) else { return 0.0 };
    let free = (track_h - h).max(1);
    clamp_scroll((thumb_top - track_top) as f32 / free as f32 * max as f32, content_h, view_h)
}

/// A page-sized step of the keys: a little less than the viewport, so a line stays in view.
pub fn page_step(view_h: i32) -> f32 {
    (view_h - 2 * LINE_H).max(LINE_H) as f32
}

/// One wheel notch: three lines.
pub const WHEEL_STEP: f32 = 3.0 * LINE_H as f32;

#[cfg(test)]
mod tests {
    use super::*;

    /// Six pixels a character.
    fn m(t: &str) -> i32 {
        t.chars().count() as i32 * 6
    }

    #[test]
    fn wrap_breaks_at_spaces_and_gives_the_first_line_less_room() {
        // "aaaa bbbb cccc" at 6 px: 24 + 6 + 24 = 54
        assert_eq!(wrap("aaaa bbbb cccc", 60, 60, &m), ["aaaa bbbb", "cccc"]);
        assert_eq!(wrap("aaaa bbbb cccc", 53, 60, &m), ["aaaa", "bbbb cccc"]);
        // a first line narrower than one word still holds that word
        assert_eq!(wrap("aaaa bbbb", 10, 60, &m), ["aaaa", "bbbb"]);
        assert_eq!(wrap("aaaaaaaaaaaa bb", 30, 30, &m), ["aaaaaaaaaaaa", "bb"]);
        // an empty text is one empty line; runs of spaces collapse
        assert_eq!(wrap("", 60, 60, &m), [""]);
        assert_eq!(wrap("a   b", 60, 60, &m), ["a b"]);
        // every line but a lone long word fits
        let text = "How many chunks the Vulkan renderer draws; the leftmost notch follows Video Settings.";
        for w in [60, 90, 150, 231, 400] {
            for line in wrap(text, w - 30, w, &m) {
                assert!(m(&line) <= w || !line.contains(' '), "{line:?} at {w}");
            }
        }
    }

    #[test]
    fn a_row_is_as_tall_as_its_description_and_at_least_a_button() {
        let g = geometry(427, 240);
        let sections = [Section {
            header: "Quality".into(),
            rows: vec![
                RowText { desc: "Short.".into(), tag: None },
                RowText { desc: "word ".repeat(40), tag: Some("High cost") },
                RowText { desc: String::new(), tag: Some("No cost") },
            ],
        }];
        let l = build(&g, &sections, &m);
        assert_eq!(l.entries.len(), 4);
        assert_eq!(l.entries[0].kind, Kind::Header("Quality".into()));
        assert_eq!((l.entries[0].y, l.entries[0].h), (0, HEADER_H));
        // one line: the button decides
        assert_eq!((l.entries[1].lines.len(), l.entries[1].h, l.entries[1].y), (1, CONTROL_H + ROW_GAP, HEADER_H));
        assert_eq!(l.entries[1].control_y(), l.entries[1].y);
        // many lines: the text decides, the button is centred, the tag took room from the first line
        let tall = &l.entries[2];
        assert!(tall.lines.len() > 2 && tall.h == tall.lines.len() as i32 * LINE_H + ROW_GAP);
        assert_eq!(tall.tag_w, m("High cost") + m(" "));
        assert_eq!(tall.control_y(), tall.y + (tall.h - ROW_GAP - CONTROL_H) / 2);
        // an empty description is one line
        assert_eq!(l.entries[3].lines, [""]);
        assert_eq!(l.content_h, l.entries[3].y + l.entries[3].h);
        assert_eq!(l.row(1).map(|e| e.y), Some(tall.y));
        assert!(l.row(3).is_none());
        // a section without rows has no header
        let l = build(&g, &[Section { header: "Empty".into(), rows: Vec::new() }], &m);
        assert!(l.entries.is_empty() && l.content_h == 0);
    }

    #[test]
    fn the_scroll_stays_inside_the_content() {
        assert_eq!(max_scroll(500, 130), 370);
        assert_eq!(max_scroll(100, 130), 0);
        assert_eq!(clamp_scroll(400.0, 500, 130), 370.0);
        assert_eq!(clamp_scroll(-1.0, 500, 130), 0.0);
        assert_eq!(clamp_scroll(50.0, 100, 130), 0.0);
        assert!(page_step(130) > 0.0 && page_step(130) < 130.0 && page_step(5) >= LINE_H as f32);
        assert_eq!(WHEEL_STEP, 30.0);
    }

    #[test]
    fn the_thumb_follows_the_scroll_and_back() {
        // nothing to scroll: no thumb
        assert_eq!(thumb(100, 130, 0.0, 58, 130), None);
        let (content, view, top) = (1300, 130, 58);
        let (t0, h) = thumb(content, view, 0.0, top, view).unwrap();
        assert_eq!(t0, top);
        assert_eq!(h, 16.max(view * view / content));
        let max = max_scroll(content, view) as f32;
        let (t1, h1) = thumb(content, view, max, top, view).unwrap();
        assert_eq!((t1 + h1, h1), (top + view, h), "the thumb reaches the end of the track");
        // the thumb is never shorter than 16 px
        assert_eq!(thumb(100_000, view, 0.0, top, view).unwrap().1, 16);
        // dragging the thumb to a place gives the scroll that puts it there (to a pixel)
        for s in [0.0, 100.0, 555.0, max] {
            let (t, _) = thumb(content, view, s, top, view).unwrap();
            let back = scroll_for_thumb(t, content, view, top, view);
            let (t_back, _) = thumb(content, view, back, top, view).unwrap();
            assert!((t_back - t).abs() <= 1, "{s}: {t} -> {back} -> {t_back}");
        }
        // above and below the track clamp
        assert_eq!(scroll_for_thumb(-100, content, view, top, view), 0.0);
        assert_eq!(scroll_for_thumb(10_000, content, view, top, view), max);
    }

    #[test]
    fn visible_entries_are_the_ones_touching_the_viewport() {
        let g = geometry(427, 240);
        let rows = (0..20).map(|i| RowText { desc: format!("row {i}"), tag: None }).collect();
        let l = build(&g, &[Section { header: "H".into(), rows }], &m);
        let n_all = l.entries.len();
        let top: Vec<_> = l.visible(0, 60).collect();
        assert!(top.len() < n_all && matches!(top[0].kind, Kind::Header(_)));
        // scrolled to the end, the last row is there and the header is not
        let end: Vec<_> = l.visible(max_scroll(l.content_h, 60), 60).collect();
        assert!(end.iter().any(|e| e.kind == Kind::Row(19)) && !end.iter().any(|e| matches!(e.kind, Kind::Header(_))));
        // a viewport taller than the content shows everything
        assert_eq!(l.visible(0, 10_000).count(), n_all);
    }
}
