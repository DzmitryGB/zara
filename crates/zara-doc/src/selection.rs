//! Selection: which objects are selected, how clicks and rubber bands change it,
//! and the undoable edits (move, delete) applied to it.
//!
//! The selection holds *selectable* nodes: the outermost non-layer ancestor of
//! whatever was clicked, so clicking a shape inside a group selects the group.

use std::collections::HashSet;

use kurbo::{Affine, Point, Rect};

use crate::{Command, Document, Kind, Node, ObjId, Paint, Style};

/// How a rubber band decides what it selects.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RectMode {
    /// Only objects fully inside the rectangle.
    Contain,
    /// Anything the rectangle touches.
    Touch,
}

/// What a mouse press means for the tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressAction {
    /// The press landed on a selected object: dragging moves the selection.
    Move,
    /// Shift-click removed an object from the selection.
    Deselected,
    /// The press landed on empty space: dragging draws a rubber band.
    Marquee,
}

#[derive(Clone, Debug, Default)]
pub struct Selection {
    ids: Vec<ObjId>,
}

impl Selection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ids(&self) -> &[ObjId] {
        &self.ids
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn contains(&self, id: ObjId) -> bool {
        self.ids.contains(&id)
    }

    pub fn clear(&mut self) {
        self.ids.clear();
    }

    /// Replace the selection with exactly `ids`.
    pub fn set(&mut self, ids: &[ObjId]) {
        self.ids.clear();
        self.ids.extend_from_slice(ids);
    }

    fn add(&mut self, id: ObjId) {
        if !self.contains(id) {
            self.ids.push(id);
        }
    }

    /// Union of the selected objects' bounds in world space.
    pub fn bounds(&self, doc: &Document) -> Option<Rect> {
        self.ids
            .iter()
            .filter_map(|id| doc.subtree_bounds(*id))
            .reduce(|a, b| a.union(b))
    }

    /// Every shape under the selection (what the renderer must draw as the moving layer).
    pub fn shape_ids(&self, doc: &Document) -> HashSet<ObjId> {
        self.ids
            .iter()
            .flat_map(|id| doc.subtree_ids(*id))
            .collect()
    }

    /// Drop ids that no longer exist (after undo, delete, ...).
    pub fn retain_existing(&mut self, doc: &Document) {
        self.ids.retain(|id| doc.node(*id).is_some());
    }

    /// Handle a mouse press at world point `p`. `tol` is the pick tolerance in
    /// world units; `additive` is the shift key.
    pub fn press(&mut self, doc: &Document, p: Point, tol: f64, additive: bool) -> PressAction {
        match doc.hit_test(p, tol).map(|h| doc.selectable_ancestor(h)) {
            Some(id) if self.contains(id) => {
                if additive {
                    self.ids.retain(|s| *s != id);
                    PressAction::Deselected
                } else {
                    PressAction::Move
                }
            }
            Some(id) => {
                if !additive {
                    self.ids.clear();
                }
                self.add(id);
                PressAction::Move
            }
            None => {
                if !additive {
                    self.ids.clear();
                }
                PressAction::Marquee
            }
        }
    }

    /// Rubber band. `RectMode::Contain` selects objects lying entirely inside `r`;
    /// `RectMode::Touch` selects anything whose outline or fill overlaps it.
    pub fn select_rect(&mut self, doc: &Document, r: Rect, mode: RectMode, additive: bool) {
        if !additive {
            self.ids.clear();
        }
        let mut done = HashSet::new();
        let mut found: Vec<ObjId> = Vec::new();
        for shape in doc.query_rect(r) {
            if !doc.is_visible(shape) {
                continue;
            }
            let anc = doc.selectable_ancestor(shape);
            if done.contains(&anc) {
                continue;
            }
            let hit = match mode {
                RectMode::Contain => doc
                    .subtree_bounds(anc)
                    .is_some_and(|b| b.x0 >= r.x0 && b.y0 >= r.y0 && b.x1 <= r.x1 && b.y1 <= r.y1),
                // Any visible part of the group touching is enough.
                RectMode::Touch => doc
                    .subtree_ids(anc)
                    .into_iter()
                    .any(|i| doc.is_visible(i) && doc.touches_rect(i, r)),
            };
            if mode == RectMode::Contain || hit {
                done.insert(anc);
            }
            if hit {
                found.push(anc);
            }
        }
        found.sort();
        for id in found {
            self.add(id);
        }
    }

    /// Select every visible top-level object on every layer.
    pub fn select_all(&mut self, doc: &Document) {
        self.ids.clear();
        for layer in doc.roots() {
            if let Some(n) = doc.node(*layer) {
                for c in n.kind.children() {
                    if doc.is_visible(*c) {
                        self.ids.push(*c);
                    }
                }
            }
        }
    }
}

impl Document {
    /// One undoable step that translates `ids` by (`dx`, `dy`) in world space.
    ///
    /// Each object's transform is relative to its parent, so the world-space
    /// delta is converted through the parent's transform.
    pub fn move_command(&self, ids: &[ObjId], dx: f64, dy: f64) -> Command {
        self.transform_command(ids, Affine::translate((dx, dy)))
    }

    /// The size of what `ids` draw, without any stroke: the union of their shapes' outlines in
    /// world space. This is the box a typed width and height refer to. (Curves are measured
    /// exactly, not by their control points, so the number is the visible size.)
    pub fn geometry_bounds(&self, ids: &[ObjId]) -> Option<Rect> {
        let mut out: Option<Rect> = None;
        for id in ids {
            for leaf in self.subtree_ids(*id) {
                let Some(n) = self.node(leaf) else { continue };
                let Some(world) = self.world_transform(leaf) else {
                    continue;
                };
                let r = match &n.kind {
                    Kind::Path(p) => {
                        let mut p = p.clone();
                        p.apply_affine(world);
                        kurbo::Shape::bounding_box(&p)
                    }
                    k => match k.local_bounds() {
                        Some(b) => crate::model::transform_rect(world, b),
                        None => continue,
                    },
                };
                out = Some(out.map_or(r, |o| o.union(r)));
            }
        }
        out
    }

    /// One undoable step that resizes `ids` so their geometry is `w` by `h` (see
    /// `geometry_bounds`), keeping the top-left corner where it is. A side that is currently
    /// flat (zero size) can't be stretched and keeps its size. Rectangles and ellipses keep
    /// their corner radius and stroke width, as with the scale handles. `None` when nothing
    /// would change or the size isn't a positive number.
    pub fn resize_command(&self, ids: &[ObjId], w: f64, h: f64) -> Option<Command> {
        if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
            return None;
        }
        let b = self.geometry_bounds(ids)?;
        let sx = if b.width() > 1e-9 { w / b.width() } else { 1.0 };
        let sy = if b.height() > 1e-9 {
            h / b.height()
        } else {
            1.0
        };
        if (sx - 1.0).abs() < 1e-12 && (sy - 1.0).abs() < 1e-12 {
            return None;
        }
        let xf = Affine::translate((b.x0, b.y0))
            * Affine::scale_non_uniform(sx, sy)
            * Affine::translate((-b.x0, -b.y0));
        Some(self.transform_command(ids, xf))
    }

    /// The box of a node's own content in its own coordinates (before its transform): a shape's
    /// local bounds, or for a container the union of its children's boxes carried through their
    /// transforms. Rotating an object about the centre of this box never moves that centre, so
    /// setting an angle again and again does not make it drift.
    fn content_box(&self, id: ObjId) -> Option<Rect> {
        let n = self.node(id)?;
        if !n.kind.is_container() {
            return n.kind.local_bounds();
        }
        let mut out: Option<Rect> = None;
        for &c in n.kind.children() {
            let Some(cn) = self.node(c) else { continue };
            let Some(b) = self.content_box(c) else {
                continue;
            };
            let b = crate::model::transform_rect(cn.transform, b);
            out = Some(out.map_or(b, |o| o.union(b)));
        }
        out
    }

    /// How far the one selected object is turned, in degrees, clockwise as it looks on screen,
    /// in (-180, 180]. `None` unless exactly one object is given: a mixed selection has no single
    /// angle.
    pub fn rotation_degrees(&self, ids: &[ObjId]) -> Option<f64> {
        let [id] = ids else { return None };
        let world = self.world_transform(*id)?;
        let c = world.as_coeffs();
        let mut deg = c[1].atan2(c[0]).to_degrees();
        if deg <= -180.0 + 1e-9 {
            deg = 180.0;
        }
        // No "-0" and no 1e-15 noise from the maths.
        Some(if deg.abs() < 1e-9 { 0.0 } else { deg })
    }

    /// One undoable step that turns the one selected object to `degrees`, about the centre of its
    /// own content. `None` when it already is at that angle, the number isn't finite, or the
    /// selection is not exactly one object.
    pub fn rotate_to_command(&self, ids: &[ObjId], degrees: f64) -> Option<Command> {
        if !degrees.is_finite() {
            return None;
        }
        let [id] = ids else { return None };
        let current = self.rotation_degrees(ids)?;
        // The difference, wrapped so that 350 against 0 turns by -10, not 350 (the shape ends up
        // the same, but a rotated copy of a symmetric shape would otherwise spin the long way).
        let mut delta = (degrees - current) % 360.0;
        if delta > 180.0 {
            delta -= 360.0;
        } else if delta <= -180.0 {
            delta += 360.0;
        }
        if delta.abs() < 1e-9 {
            return None;
        }
        let n = self.node(*id)?;
        let parent_world = n
            .parent
            .and_then(|p| self.world_transform(p))
            .unwrap_or(Affine::IDENTITY);
        let world = parent_world * n.transform;
        let centre = world * self.content_box(*id)?.center();
        let xf = Affine::rotate_about(delta.to_radians(), centre);
        // Straight to the transform: going through `transform_command` would turn a half-turn of a
        // rectangle into a "resize", which keeps its look but loses the angle.
        Some(Command::SetTransform {
            id: *id,
            transform: parent_world.inverse() * xf * parent_world * n.transform,
        })
    }

    /// One undoable step that applies the world-space affine `xf` to each of `ids`
    /// (scale, rotate, skew, move...). Because each transform is relative to its
    /// parent, `xf` is conjugated by the parent's world transform, so a selection
    /// inside a rotated or scaled group still transforms as the user sees it.
    pub fn transform_command(&self, ids: &[ObjId], xf: Affine) -> Command {
        self.transform_nodes(ids.iter().filter_map(|id| self.node(*id)), xf)
    }

    /// Like `transform_command`, but for nodes as they were at the start of a drag (`originals`,
    /// copies taken then). The commands set absolute values, so applying them frame after frame
    /// while the document already holds the previous frame's result still gives exactly what
    /// `xf` asks of the original shapes.
    pub fn transform_command_from(&self, originals: &[Node], xf: Affine) -> Command {
        self.transform_nodes(originals.iter(), xf)
    }

    fn transform_nodes<'a>(&self, nodes: impl Iterator<Item = &'a Node>, xf: Affine) -> Command {
        let mut cmds = Vec::new();
        for n in nodes {
            let id = n.id;
            let parent_world = n
                .parent
                .and_then(|p| self.world_transform(p))
                .unwrap_or(Affine::IDENTITY);
            if let Some(resize) = resize_in_place(id, n, parent_world, xf) {
                cmds.extend(resize);
                continue;
            }
            let transform = parent_world.inverse() * xf * parent_world * n.transform;
            cmds.push(Command::SetTransform { id, transform });
        }
        Command::Batch(cmds)
    }

    /// A command that changes the style of every painted shape in `ids` (and inside any
    /// groups among them) by applying `f` to a copy of its current style.
    pub fn restyle_command(&self, ids: &[ObjId], f: impl Fn(&mut Style)) -> Command {
        let mut cmds = Vec::new();
        for id in ids {
            for shape in self.subtree_ids(*id) {
                let Some(n) = self.node(shape) else { continue };
                if n.kind.is_container() {
                    continue;
                }
                let mut style = n.style.clone();
                f(&mut style);
                if style != n.style {
                    cmds.push(Command::SetStyle {
                        id: shape,
                        style: Box::new(style),
                    });
                }
            }
        }
        Command::Batch(cmds)
    }

    /// The style of the first painted shape in `ids` (looking inside groups), which is
    /// what a properties panel shows for a selection.
    pub fn first_style(&self, ids: &[ObjId]) -> Option<Style> {
        ids.iter()
            .flat_map(|id| self.subtree_ids(*id))
            .filter_map(|id| self.node(id))
            .find(|n| !n.kind.is_container())
            .map(|n| n.style.clone())
    }

    /// One undoable step that removes `ids` (and everything under them).
    pub fn delete_command(&self, ids: &[ObjId]) -> Command {
        Command::Batch(
            ids.iter()
                .filter(|id| self.node(**id).is_some())
                .map(|id| Command::Remove { id: *id })
                .collect(),
        )
    }
}

/// A rectangle or ellipse that `xf` merely resizes (an axis-aligned scale in the shape's own
/// frame) is resized by changing its size, not by scaling its transform, so the corner radius
/// and the stroke width keep their size, as in PowerPoint and Xara. Returns the commands that
/// do it, or `None` when the change is anything else (a rotation, a shear, a move, a collapse)
/// or the shape is something else; the caller then applies `xf` to the transform as usual.
///
/// Gradients are re-fitted so they still stretch with the shape, and a rectangle's radius is
/// kept unless the new size is too small for it. A flip needs no special care: a mirrored
/// rectangle or ellipse looks the same.
fn resize_in_place(id: ObjId, n: &Node, parent_world: Affine, xf: Affine) -> Option<Vec<Command>> {
    if !matches!(n.kind, Kind::Rect { .. } | Kind::Ellipse { .. }) {
        return None;
    }
    let world = parent_world * n.transform;
    if world.determinant().abs() < 1e-12 {
        return None;
    }
    // What `xf` does, seen from inside the shape: x' = kx x + bx, y' = ky y + by.
    let b = world.inverse() * xf * world;
    let c = b.as_coeffs();
    let (kx, ky, bx, by) = (c[0], c[3], c[4], c[5]);
    let big = kx.abs().max(ky.abs()).max(1.0);
    if c[1].abs() > 1e-9 * big || c[2].abs() > 1e-9 * big {
        return None; // rotated or sheared
    }
    if (kx - 1.0).abs() < 1e-9 && (ky - 1.0).abs() < 1e-9 {
        return None; // a move: nothing to resize
    }
    if kx.abs() < 1e-6 || ky.abs() < 1e-6 {
        return None; // collapsed
    }
    let ordered = |a: f64, b: f64| (a.min(b), a.max(b));
    let (kind, origin) = match n.kind {
        Kind::Rect { w, h, radius } => {
            let (x0, x1) = ordered(bx, kx * w + bx);
            let (y0, y1) = ordered(by, ky * h + by);
            let (nw, nh) = (x1 - x0, y1 - y0);
            (
                Kind::Rect {
                    w: nw,
                    h: nh,
                    radius: crate::tools::clamp_radius(radius, nw, nh),
                },
                (x0, y0),
            )
        }
        Kind::Ellipse { rx, ry } => (
            Kind::Ellipse {
                rx: rx * kx.abs(),
                ry: ry * ky.abs(),
            },
            (bx, by),
        ),
        _ => return None,
    };
    // The shape's own frame moves to its new origin; paints are expressed in the old frame, so
    // they are carried across: old frame, then the resize, then into the new frame.
    let shift = Affine::translate(origin);
    let carry = |p: &Paint| -> Paint {
        let mut p = p.clone();
        match &mut p {
            Paint::Linear { transform, .. } | Paint::Radial { transform, .. } => {
                *transform = shift.inverse() * b * *transform;
            }
            Paint::Solid(_) => {}
        }
        p
    };
    let mut cmds = vec![
        Command::SetKind { id, kind },
        Command::SetTransform {
            id,
            transform: n.transform * shift,
        },
    ];
    let mut style = n.style.clone();
    style.fill = style.fill.as_ref().map(carry);
    if let Some(stroke) = style.stroke.as_mut() {
        stroke.paint = carry(&stroke.paint);
    }
    if style != n.style {
        cmds.push(Command::SetStyle {
            id,
            style: Box::new(style),
        });
    }
    Some(cmds)
}
