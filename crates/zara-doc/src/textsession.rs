//! Editing text on the canvas: a caret and selection over one text object (or over text that
//! will exist as soon as the first character is typed), driven by keys and mouse positions.
//!
//! Typing, deleting and pasting merge into one undo step per run; moving the caret or
//! clicking ends the run. A new text object is created by the first character typed, in the
//! same undo step as that run, so clicking with the text tool and leaving again changes
//! nothing.

use kurbo::{Affine, BezPath, Line, Point, Rect, Shape};
use zara_text::edit::{self, Key, Selection as TextSel};
use zara_text::{layout, Align, TextStyle};

use crate::tools::{text_shape, NewShape};
use crate::{Command, DocError, Editor, Kind, Node, ObjId, SubTree};

/// Merge key of the typing runs (no other edit uses it).
const TEXT_RUN: u64 = 0x5445_5854;

/// What editing text has put on the canvas: SVG path data in world space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    /// The text box.
    pub frame: String,
    /// The selected characters (empty when nothing is selected).
    pub selection: String,
    /// The caret, a line.
    pub caret: String,
}

/// The outcome of a key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyResult {
    /// The text changed (so the document did).
    pub changed: bool,
    /// The area to repaint.
    pub dirty: Option<Rect>,
    /// The text object this key created, when it was the first character typed.
    pub created: Option<ObjId>,
}

pub struct TextSession {
    obj: Option<ObjId>,
    /// Where a not-yet-created text will go (top-left, world) and its wrap width.
    pending: Option<(Point, Option<f64>)>,
    /// The style of a not-yet-created text.
    style: TextStyle,
    pub sel: TextSel,
    /// Was the object made by this session (so an empty ending leaves no trace at all)?
    created: bool,
    /// The undo depth right after the object was made: while it is unchanged, the typing since
    /// is still part of the one undo step that made it.
    created_depth: usize,
}

impl TextSession {
    /// Edit the existing text object `id`, caret at its end.
    pub fn edit(ed: &mut Editor, id: ObjId) -> Option<Self> {
        let Kind::Text { text, style, .. } = &ed.doc.node(id)?.kind else {
            return None;
        };
        let end = text.len();
        let style = style.clone();
        ed.seal();
        Some(Self {
            obj: Some(id),
            pending: None,
            style,
            sel: TextSel::at(end),
            created: false,
            created_depth: 0,
        })
    }

    /// Start text that will appear at `at` (top-left, world) once something is typed. With
    /// `width` it is area text that wraps there.
    pub fn start_new(ed: &mut Editor, at: Point, width: Option<f64>, style: TextStyle) -> Self {
        ed.seal();
        Self {
            obj: None,
            pending: Some((at, width)),
            style,
            sel: TextSel::default(),
            created: false,
            created_depth: 0,
        }
    }

    /// The text object being edited (`None` while nothing has been typed into a new one).
    pub fn object(&self) -> Option<ObjId> {
        self.obj
    }

    pub fn is_pending(&self) -> bool {
        self.obj.is_none()
    }

    /// Text, style, wrap width and the local-to-world transform of what is being edited.
    fn parts(&self, ed: &Editor) -> Option<(String, TextStyle, Option<f64>, Affine)> {
        if let Some(id) = self.obj {
            let Kind::Text { text, style, width } = &ed.doc.node(id)?.kind else {
                return None;
            };
            return Some((
                text.clone(),
                style.clone(),
                *width,
                ed.doc.world_transform(id)?,
            ));
        }
        let (at, width) = self.pending?;
        Some((
            String::new(),
            self.style.clone(),
            width,
            Affine::translate(at.to_vec2()),
        ))
    }

    /// Is the session still valid? False once its object is gone or is no longer text (after
    /// an undo, say). Also pulls the selection back inside the text.
    pub fn refresh(&mut self, ed: &Editor) -> bool {
        let Some((text, ..)) = self.parts(ed) else {
            return false;
        };
        self.sel.anchor = self.sel.anchor.min(text.len());
        self.sel.caret = self.sel.caret.min(text.len());
        true
    }

    /// Put the caret where a click at world point `p` lands; `extend` keeps the anchor (a
    /// drag or Shift-click).
    pub fn place_caret(&mut self, ed: &mut Editor, p: Point, extend: bool) {
        let Some((text, style, width, world)) = self.parts(ed) else {
            return;
        };
        let local = world.inverse() * p;
        let l = layout(&text, &style, width);
        self.sel.move_to(l.hit(local.x, local.y), extend);
        ed.seal();
    }

    /// Select the word at world point `p` (a double click), without the space after it.
    pub fn select_word_at(&mut self, ed: &mut Editor, p: Point) {
        let Some((text, style, width, world)) = self.parts(ed) else {
            return;
        };
        let local = world.inverse() * p;
        let (a, b) = layout(&text, &style, width).word_at(local.x, local.y);
        self.sel.anchor = a;
        self.sel.caret = b;
        ed.seal();
    }

    /// Select all of the text (a triple click).
    pub fn select_all(&mut self, ed: &mut Editor) {
        let Some((text, ..)) = self.parts(ed) else {
            return;
        };
        self.sel.anchor = 0;
        self.sel.caret = text.len();
        ed.seal();
    }

    /// End the session. Text with nothing in it (or only spaces and line breaks) is invisible
    /// and cannot be clicked, so the object is removed rather than left behind. When this
    /// session made it and no caret move has split the typing, the whole run is taken back
    /// as if the text had never been started; otherwise the removal is one undo step of its
    /// own. Returns the area to repaint when the document changed.
    pub fn finish(&mut self, ed: &mut Editor) -> Option<Rect> {
        let id = self.obj.take()?;
        let empty = match ed.doc.node(id).map(|n| &n.kind) {
            Some(Kind::Text { text, .. }) => text.trim().is_empty(),
            _ => false,
        };
        if !empty {
            return None;
        }
        if self.created && ed.undo_depth() == self.created_depth {
            if let Ok(Some(dirty)) = ed.discard_run(TEXT_RUN) {
                return dirty;
            }
        }
        ed.exec_merging(Command::Remove { id }, TEXT_RUN)
            .ok()
            .flatten()
    }

    /// Apply a key. Typing creates the text object when this is the first character.
    pub fn key(
        &mut self,
        ed: &mut Editor,
        parent: ObjId,
        key: Key,
        extend: bool,
    ) -> Result<KeyResult, DocError> {
        let Some((text, style, width, _)) = self.parts(ed) else {
            return Ok(KeyResult::default());
        };
        let l = layout(&text, &style, width);
        let Some(new_text) = edit::apply(&mut self.sel, &text, &l, key, extend) else {
            ed.seal(); // moving the caret ends the typing run
            return Ok(KeyResult::default());
        };
        if new_text == text {
            return Ok(KeyResult::default());
        }
        let mut out = KeyResult {
            changed: true,
            ..Default::default()
        };
        if let Some(id) = self.obj {
            let moved = ed
                .doc
                .node(id)
                .and_then(|n| reanchored((&text, &style), (&new_text, &style), width, n.transform));
            let set = Command::SetKind {
                id,
                kind: Kind::Text {
                    text: new_text,
                    style,
                    width,
                },
            };
            let cmd = match moved {
                Some(transform) => {
                    Command::Batch(vec![set, Command::SetTransform { id, transform }])
                }
                None => set,
            };
            out.dirty = ed.exec_merging(cmd, TEXT_RUN)?;
        } else {
            let (at, width) = self.pending.take().expect("pending without object");
            let NewShape {
                kind,
                transform,
                style: paint,
            } = text_shape(at, &new_text, style.clone(), width);
            // The click point is the anchor: centred text starts half its width to the left of it.
            let transform = reanchored(("", &style), (&new_text, &style), width, transform)
                .unwrap_or(transform);
            let id = ed.doc.alloc_id();
            let index = ed.doc.node(parent).map_or(0, |n| n.kind.children().len());
            let node = Node::new(id, kind)
                .with_transform(transform)
                .with_style(paint);
            ed.seal();
            out.dirty = ed.exec_merging(
                Command::Add {
                    parent: Some(parent),
                    index,
                    subtree: SubTree::single(node),
                },
                TEXT_RUN,
            )?;
            self.obj = Some(id);
            self.created = true;
            self.created_depth = ed.undo_depth();
            out.created = Some(id);
        }
        Ok(out)
    }

    /// The selected characters, for copying.
    pub fn selected_text(&self, ed: &Editor) -> String {
        let Some((text, ..)) = self.parts(ed) else {
            return String::new();
        };
        let (a, b) = self.sel.range();
        text.get(a..b).unwrap_or("").to_string()
    }

    /// The text's style (of the object, or of the text about to be created).
    pub fn style(&self, ed: &Editor) -> TextStyle {
        self.parts(ed)
            .map_or_else(|| self.style.clone(), |(_, s, ..)| s)
    }

    /// Change the style of the text being edited.
    pub fn set_style(
        &mut self,
        ed: &mut Editor,
        change: impl Fn(&mut TextStyle),
    ) -> Result<Option<Rect>, DocError> {
        match self.obj {
            Some(id) => {
                let dirty = ed.restyle_text(&[id], change)?;
                if let Some(Kind::Text { style, .. }) = ed.doc.node(id).map(|n| &n.kind) {
                    self.style = style.clone();
                }
                Ok(dirty)
            }
            None => {
                change(&mut self.style);
                Ok(None)
            }
        }
    }

    /// The frame, selection and caret to draw, in world space.
    pub fn overlay(&self, ed: &Editor) -> Overlay {
        let Some((text, style, width, world)) = self.parts(ed) else {
            return Overlay::default();
        };
        let l = layout(&text, &style, width);
        let mut frame = Rect::new(0.0, 0.0, width.unwrap_or(l.width).max(2.0), l.height);
        if let Some(w) = width {
            frame.x1 = w;
        }
        let rects_path = |rects: &[Rect]| {
            let mut p = BezPath::new();
            for r in rects {
                p.extend(r.to_path(0.1));
            }
            (world * p).to_svg()
        };
        let (a, b) = self.sel.range();
        let selection = if a == b {
            String::new()
        } else {
            rects_path(&l.selection_rects(a, b))
        };
        let c = l.caret(self.sel.caret);
        let caret = (world * Line::new((c.x0, c.y0), (c.x0, c.y1)).to_path(0.1)).to_svg();
        Overlay {
            frame: rects_path(&[frame]),
            selection,
            caret,
        }
    }
}

/// How far along its own width the anchor of point text sits: the left edge, the middle or the
/// right edge. Justified text has no box to spread in, so it anchors left.
fn anchor_factor(a: Align) -> f64 {
    match a {
        Align::Start | Align::Justify => 0.0,
        Align::Center => 0.5,
        Align::End => 1.0,
    }
}

/// Point text keeps its aligned anchor where it was while it changes width: centred text grows
/// both ways around its middle and right-aligned text grows to the left. This is the transform
/// that does it (area text has a fixed box and needs none).
fn reanchored(
    old: (&str, &TextStyle),
    new: (&str, &TextStyle),
    width: Option<f64>,
    transform: Affine,
) -> Option<Affine> {
    if width.is_some() {
        return None;
    }
    let f = anchor_factor(new.1.align);
    if f == 0.0 {
        return None;
    }
    let before = layout(old.0, old.1, None).width;
    let after = layout(new.0, new.1, None).width;
    let dx = -(after - before) * f;
    (dx.abs() > 1e-9).then(|| transform * Affine::translate((dx, 0.0)))
}

impl Editor {
    /// Change the style of each text object in `ids` (others are skipped) as one undo step.
    /// Returns the area to repaint, or `None` when nothing was text.
    pub fn restyle_text(
        &mut self,
        ids: &[ObjId],
        change: impl Fn(&mut TextStyle),
    ) -> Result<Option<Rect>, DocError> {
        let mut cmds = Vec::new();
        for &id in ids {
            if let Some(Node {
                kind: Kind::Text { text, style, width },
                transform,
                ..
            }) = self.doc.node(id)
            {
                let mut s = style.clone();
                change(&mut s);
                if &s != style {
                    // A new size or weight changes the width: keep the aligned anchor in place.
                    if let Some(transform) =
                        reanchored((text, style), (text, &s), *width, *transform)
                    {
                        cmds.push(Command::SetTransform { id, transform });
                    }
                    cmds.push(Command::SetKind {
                        id,
                        kind: Kind::Text {
                            text: text.clone(),
                            style: s,
                            width: *width,
                        },
                    });
                }
            }
        }
        match cmds.len() {
            0 => Ok(None),
            1 => self.exec(cmds.pop().expect("one command")),
            _ => self.exec(Command::Batch(cmds)),
        }
    }
}
