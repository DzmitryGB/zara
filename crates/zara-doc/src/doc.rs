use std::collections::HashMap;

use kurbo::{ParamCurveNearest, Point, Rect};
use rstar::primitives::{GeomWithData, Rectangle};
use rstar::{RTree, AABB};

use crate::model::{mean_scale, transform_rect};
use crate::{Kind, Node, ObjId};

#[derive(Debug, PartialEq, Eq)]
pub enum DocError {
    NoSuchNode(ObjId),
    DuplicateId(ObjId),
    NotAContainer(ObjId),
    /// A layer must be top-level, anything else must have a parent.
    BadParent(ObjId),
    /// Moving a node into its own subtree.
    Cycle(ObjId),
    BadIndex,
    WrongKind(ObjId),
    /// A boolean operation needs at least two shapes.
    TooFewShapes,
    /// A boolean operation left nothing.
    EmptyResult,
    /// None of the selected objects can be changed by this operation.
    NothingToDo,
}

impl std::fmt::Display for DocError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for DocError {}

type Entry = GeomWithData<Rectangle<[f64; 2]>, ObjId>;

fn entry(id: ObjId, r: Rect) -> Entry {
    GeomWithData::new(Rectangle::from_corners([r.x0, r.y0], [r.x1, r.y1]), id)
}

#[derive(Default)]
pub struct Document {
    pub(crate) nodes: HashMap<ObjId, Node>,
    /// Top-level layers, bottom to top.
    pub(crate) roots: Vec<ObjId>,
    pub(crate) next_id: u64,
    /// World-space bounds (including stroke) of every shape, mirrored in `index`.
    pub(crate) bounds: HashMap<ObjId, Rect>,
    pub(crate) index: RTree<Entry>,
    /// Bumped by every edit that can change which objects are drawn or in what order
    /// (adding, removing, moving, showing or hiding). Edits that only change a shape's
    /// look or place leave it alone.
    pub(crate) structure_epoch: u64,
}

impl Document {
    /// See the field of the same name: a changed value means the list of drawn objects
    /// (not just their appearance) may have changed.
    pub fn structure_epoch(&self) -> u64 {
        self.structure_epoch
    }

    pub fn new() -> Self {
        Self {
            next_id: 1,
            ..Self::default()
        }
    }

    pub fn alloc_id(&mut self) -> ObjId {
        let id = ObjId(self.next_id);
        self.next_id += 1;
        id
    }

    pub fn node(&self, id: ObjId) -> Option<&Node> {
        self.nodes.get(&id)
    }

    pub fn roots(&self) -> &[ObjId] {
        &self.roots
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// World-space bounds of a shape, if it is one.
    pub fn bounds_of(&self, id: ObjId) -> Option<Rect> {
        self.bounds.get(&id).copied()
    }

    /// Transform from a node's local space to the world.
    pub fn world_transform(&self, id: ObjId) -> Option<kurbo::Affine> {
        let mut t = kurbo::Affine::IDENTITY;
        let mut cur = Some(id);
        while let Some(c) = cur {
            let n = self.nodes.get(&c)?;
            t = n.transform * t;
            cur = n.parent;
        }
        Some(t)
    }

    /// False if the node or any ancestor is hidden.
    pub fn is_visible(&self, id: ObjId) -> bool {
        let mut cur = Some(id);
        while let Some(c) = cur {
            match self.nodes.get(&c) {
                Some(n) if n.visible => cur = n.parent,
                _ => return false,
            }
        }
        true
    }

    /// The clip paths that apply to `id` (those of its ancestors, outermost first), each with the
    /// transform that takes the owning node's space to the world.
    pub fn clips_of(&self, id: ObjId) -> Vec<(kurbo::Affine, &kurbo::BezPath)> {
        let mut chain = Vec::new();
        let mut cur = self.nodes.get(&id).and_then(|n| n.parent);
        while let Some(p) = cur {
            let Some(n) = self.nodes.get(&p) else { break };
            if let Some(c) = &n.clip {
                if let Some(w) = self.world_transform(p) {
                    chain.push((w, c));
                }
            }
            cur = n.parent;
        }
        chain.reverse();
        chain
    }

    /// Is the world point `p` inside every clip that applies to `id`?
    pub fn inside_clips(&self, id: ObjId, p: Point) -> bool {
        self.clips_of(id).into_iter().all(|(w, c)| {
            w.determinant().abs() > 1e-12 && crate::geom::winding(c, w.inverse() * p) != 0
        })
    }

    /// World-space bounds of a shape, limited to what its ancestors' clips let through;
    /// `None` if it has no geometry or the clips hide it entirely.
    pub(crate) fn compute_bounds(&self, id: ObjId) -> Option<Rect> {
        let n = self.nodes.get(&id)?;
        let local = n.kind.local_bounds()?;
        let world = self.world_transform(id)?;
        let mut r = transform_rect(world, local);
        if let Some(s) = &n.style.stroke {
            r = r.inflate(
                s.width * 0.5 * mean_scale(world),
                s.width * 0.5 * mean_scale(world),
            );
        }
        for (w, c) in self.clips_of(id) {
            let c = transform_rect(w, kurbo::Shape::bounding_box(c));
            // (kurbo's `intersect` clamps disjoint boxes to a zero-size one, so test first.)
            let (x0, y0) = (r.x0.max(c.x0), r.y0.max(c.y0));
            let (x1, y1) = (r.x1.min(c.x1), r.y1.min(c.y1));
            if x1 < x0 || y1 < y0 {
                return None;
            }
            r = Rect::new(x0, y0, x1, y1);
        }
        Some(r)
    }

    /// Recompute and re-index bounds for `id` and its descendants. Returns the
    /// union of old and new bounds (the dirty rectangle), if any shape was touched.
    pub(crate) fn refresh_bounds(&mut self, id: ObjId) -> Option<Rect> {
        let mut dirty: Option<Rect> = None;
        let mut stack = vec![id];
        while let Some(cur) = stack.pop() {
            let Some(n) = self.nodes.get(&cur) else {
                continue;
            };
            stack.extend(n.kind.children().iter().copied());
            let old = self.bounds.remove(&cur);
            if let Some(o) = old {
                self.index.remove(&entry(cur, o));
                dirty = Some(dirty.map_or(o, |d| d.union(o)));
            }
            if let Some(new) = self.compute_bounds(cur) {
                self.bounds.insert(cur, new);
                self.index.insert(entry(cur, new));
                dirty = Some(dirty.map_or(new, |d| d.union(new)));
            }
        }
        dirty
    }

    /// Drop `id`'s index entry and bounds (the node itself stays).
    pub(crate) fn unindex(&mut self, id: ObjId) -> Option<Rect> {
        let old = self.bounds.remove(&id)?;
        self.index.remove(&entry(id, old));
        Some(old)
    }

    /// Rebuild the spatial index from scratch (bulk load); used after loading.
    pub(crate) fn rebuild_index(&mut self) {
        self.bounds.clear();
        let ids: Vec<ObjId> = self.nodes.keys().copied().collect();
        let mut entries = Vec::new();
        for id in ids {
            if let Some(b) = self.compute_bounds(id) {
                self.bounds.insert(id, b);
                entries.push(entry(id, b));
            }
        }
        self.index = RTree::bulk_load(entries);
    }

    /// `id` and all its descendants, parents before children.
    pub fn subtree_ids(&self, id: ObjId) -> Vec<ObjId> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(cur) = stack.pop() {
            if let Some(n) = self.nodes.get(&cur) {
                out.push(cur);
                stack.extend(n.kind.children().iter().rev().copied());
            }
        }
        out
    }

    /// Union of the world bounds of every shape in the subtree (`None` if it has none).
    pub fn subtree_bounds(&self, id: ObjId) -> Option<Rect> {
        self.subtree_ids(id)
            .into_iter()
            .filter_map(|i| self.bounds.get(&i).copied())
            .reduce(|a, b| a.union(b))
    }

    /// Shapes whose bounds intersect `r`, in no particular order.
    pub fn query_rect(&self, r: Rect) -> Vec<ObjId> {
        let env = AABB::from_corners([r.x0, r.y0], [r.x1, r.y1]);
        self.index
            .locate_in_envelope_intersecting(env)
            .map(|e| e.data)
            .collect()
    }

    /// Paint order key: path of child indices from the root. Larger = on top.
    fn order_key(&self, id: ObjId) -> Vec<usize> {
        let mut key = Vec::new();
        let mut cur = id;
        while let Some(n) = self.nodes.get(&cur) {
            let siblings: &[ObjId] = match n.parent.and_then(|p| self.nodes.get(&p)) {
                Some(p) => p.kind.children(),
                None => &self.roots,
            };
            key.push(siblings.iter().position(|s| *s == cur).unwrap_or(0));
            match n.parent {
                Some(p) => cur = p,
                None => break,
            }
        }
        key.reverse();
        key
    }

    fn hits_shape(&self, id: ObjId, p: Point, tol: f64) -> bool {
        let Some(n) = self.nodes.get(&id) else {
            return false;
        };
        let Some(world) = self.world_transform(id) else {
            return false;
        };
        let local = world.inverse() * p;
        if matches!(n.kind, Kind::Text { .. }) {
            // Text is picked anywhere in its box, not only on the strokes of the letters.
            return n.kind.local_bounds().is_some_and(|b| b.contains(local));
        }
        let Some(path) = n.kind.local_path() else {
            return false;
        };
        let solid = n.style.fill.is_some() || matches!(n.kind, Kind::Image { .. });
        if solid && crate::geom::winding(&path, local) != 0 {
            return true;
        }
        let scale = mean_scale(world).max(1e-12);
        let reach = n.style.stroke.as_ref().map_or(0.0, |s| s.width * 0.5) + tol / scale;
        if n.style.stroke.is_some() {
            return path
                .segments()
                .any(|seg| seg.nearest(local, 1e-3).distance_sq <= reach * reach);
        }
        false
    }

    /// Does the painted shape `id` overlap the world-space rectangle `r`? Uses the real
    /// outline (flattened curves, stroke width included), not the bounding box, so a
    /// rotated ellipse whose box merely covers `r` does not count.
    pub fn touches_rect(&self, id: ObjId, r: Rect) -> bool {
        let Some(n) = self.nodes.get(&id) else {
            return false;
        };
        let (Some(world), Some(local)) = (self.world_transform(id), n.kind.local_path()) else {
            return false;
        };
        let path = world * local;
        // Outline (and stroke) within reach of the rectangle?
        let reach = n
            .style
            .stroke
            .as_ref()
            .map_or(0.0, |s| s.width * 0.5 * mean_scale(world));
        let grown = r.inflate(reach, reach);
        let mut hit = false;
        let (mut start, mut last) = (Point::ZERO, Point::ZERO);
        kurbo::flatten(path.elements().iter().copied(), 0.05, |el| match el {
            kurbo::PathEl::MoveTo(p) => (start, last) = (p, p),
            kurbo::PathEl::LineTo(p) => {
                hit |= segment_hits_rect(last, p, grown);
                last = p;
            }
            kurbo::PathEl::ClosePath => {
                hit |= segment_hits_rect(last, start, grown);
                last = start;
            }
            _ => {}
        });
        if hit {
            return true;
        }
        // Otherwise the rectangle can only touch by lying inside the filled area.
        n.style.fill.is_some()
            && crate::geom::winding(&path, Point::new((r.x0 + r.x1) * 0.5, (r.y0 + r.y1) * 0.5))
                != 0
    }

    /// Topmost visible shape under `p` (world space). `tol` is a stroke
    /// pick tolerance in world units.
    pub fn hit_test(&self, p: Point, tol: f64) -> Option<ObjId> {
        let env = AABB::from_corners([p.x - tol, p.y - tol], [p.x + tol, p.y + tol]);
        let mut best: Option<(Vec<usize>, ObjId)> = None;
        for e in self.index.locate_in_envelope_intersecting(env) {
            let id = e.data;
            if !self.is_visible(id) || !self.hits_shape(id, p, tol) || !self.inside_clips(id, p) {
                continue;
            }
            let key = self.order_key(id);
            if best.as_ref().is_none_or(|(k, _)| key > *k) {
                best = Some((key, id));
            }
        }
        best.map(|(_, id)| id)
    }

    /// The outermost non-layer ancestor of `id` (what a click selects).
    pub fn selectable_ancestor(&self, id: ObjId) -> ObjId {
        let mut cur = id;
        while let Some(p) = self.nodes.get(&cur).and_then(|n| n.parent) {
            if matches!(
                self.nodes.get(&p).map(|n| &n.kind),
                Some(Kind::Layer { .. })
            ) {
                break;
            }
            cur = p;
        }
        cur
    }

    /// Consistency check used by tests: cached bounds and the index match a
    /// from-scratch computation, and the tree is well formed.
    pub fn check_invariants(&self) -> Result<(), String> {
        let mut shapes = 0;
        for (id, n) in &self.nodes {
            match (self.compute_bounds(*id), self.bounds.get(id)) {
                (Some(a), Some(b)) if a == *b => shapes += 1,
                (None, None) => {}
                (a, b) => return Err(format!("bounds mismatch for {id:?}: {a:?} vs {b:?}")),
            }
            for c in n.kind.children() {
                match self.nodes.get(c) {
                    Some(cn) if cn.parent == Some(*id) => {}
                    _ => return Err(format!("child {c:?} of {id:?} missing or misparented")),
                }
            }
            match n.parent {
                None if !self.roots.contains(id) => return Err(format!("{id:?} orphaned")),
                Some(p) if !self.nodes.contains_key(&p) => {
                    return Err(format!("{id:?} has missing parent"))
                }
                _ => {}
            }
        }
        if self.index.size() != shapes {
            return Err(format!(
                "index has {} entries, expected {shapes}",
                self.index.size()
            ));
        }
        Ok(())
    }
}

/// Does the segment `a`-`b` touch `r` (Liang-Barsky clipping)?
fn segment_hits_rect(a: Point, b: Point, r: Rect) -> bool {
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    for (p, q) in [
        (-dx, a.x - r.x0),
        (dx, r.x1 - a.x),
        (-dy, a.y - r.y0),
        (dy, r.y1 - a.y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}
