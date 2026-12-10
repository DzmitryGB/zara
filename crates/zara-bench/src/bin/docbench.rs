//! Document-core benchmark against the M1 budgets.
//!
//! Usage: docbench [--objects N] [--flat]
//!
//! Builds an N-object document (default 100k), then measures: opening a saved
//! file, click hit-tests, and undo/redo steps (single edits and a 1,000-object
//! move). `--flat` puts every object directly in one layer (worst case for
//! paint-order lookups); otherwise objects are spread over groups of 1,000.
//! Exits non-zero if a budget is missed.

use std::time::Instant;

use zara_doc::kurbo::{Affine, Point, Rect};
use zara_doc::snap::{snap_box, SnapConfig};
use zara_doc::{Command, Document, Editor, Kind, Node, ObjId, Style, SubTree};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn f(&mut self) -> f64 {
        (self.next() >> 40) as f64 / (1u64 << 24) as f64
    }
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f64 * p) as usize]
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: usize = args
        .iter()
        .position(|a| a == "--objects")
        .and_then(|i| args.get(i + 1)?.parse().ok())
        .unwrap_or(100_000);
    let flat = args.iter().any(|a| a == "--flat");
    let mut rng = Rng(0x5EED_1234_ABCD_0001);
    let mut ok = true;
    let mut check = |name: &str, value: f64, budget: f64| {
        let pass = value <= budget;
        println!(
            "  {name}: {value:.3} ms (budget {budget} ms) {}",
            if pass { "ok" } else { "FAIL" }
        );
        ok &= pass;
    };

    // Build.
    let t = Instant::now();
    let mut ed = Editor::new();
    let layer = ed.doc.roots()[0];
    let mut parents = vec![layer];
    let mut ids: Vec<ObjId> = Vec::with_capacity(n);
    for i in 0..n {
        if !flat && i % 1000 == 0 {
            let gid = ed.doc.alloc_id();
            let index = ed.doc.node(layer).unwrap().kind.children().len();
            let g = Node::new(gid, Kind::Group { children: vec![] });
            ed.doc
                .apply(Command::Add {
                    parent: Some(layer),
                    index,
                    subtree: SubTree::single(g),
                })
                .unwrap();
            parents.push(gid);
        }
        let parent = *parents.last().unwrap();
        let id = ed.doc.alloc_id();
        let (x, y) = (rng.f() * 6000.0, rng.f() * 4000.0);
        let kind = if i % 2 == 0 {
            Kind::Rect {
                w: 5.0 + rng.f() * 55.0,
                h: 5.0 + rng.f() * 55.0,
                radius: 0.0,
            }
        } else {
            Kind::Ellipse {
                rx: 3.0 + rng.f() * 30.0,
                ry: 3.0 + rng.f() * 30.0,
            }
        };
        let node = Node::new(id, kind)
            .with_transform(Affine::translate((x, y)))
            .with_style(Style::fill([rng.next() as u8, rng.next() as u8, 90, 255]));
        let index = ed.doc.node(parent).unwrap().kind.children().len();
        ed.doc
            .apply(Command::Add {
                parent: Some(parent),
                index,
                subtree: SubTree::single(node),
            })
            .unwrap();
        ids.push(id);
    }
    println!(
        "objects={} layout={} built in {:.0} ms",
        ids.len(),
        if flat { "flat" } else { "groups-of-1000" },
        ms(t)
    );

    // Open.
    let mut bytes = Vec::new();
    ed.doc.save(&mut bytes).unwrap();
    println!("file size: {:.1} MB", bytes.len() as f64 / 1e6);
    println!("open:");
    let t = Instant::now();
    let loaded = Document::load(&bytes[..]).unwrap();
    check(&format!("load {n}-object file"), ms(t), 1000.0);
    assert_eq!(loaded.len(), ed.doc.len());
    // SVG export has no budget in the plan; report it so regressions are visible.
    let t = Instant::now();
    let svg = zara_doc::svg::to_svg(&ed.doc);
    println!(
        "  svg export of {n} objects: {:.0} ms, {:.1} MB",
        ms(t),
        svg.len() as f64 / 1e6
    );

    // Hit tests.
    println!("hit test (2,000 random clicks):");
    let mut times = Vec::new();
    let mut hits = 0;
    for _ in 0..2000 {
        let p = Point::new(rng.f() * 6000.0, rng.f() * 4000.0);
        let t = Instant::now();
        hits += ed.doc.hit_test(p, 2.0).is_some() as usize;
        times.push(ms(t));
    }
    println!("  hits={hits}/2000");
    println!(
        "  p50={:.4} ms p99={:.4}",
        pct(&mut times, 0.5),
        pct(&mut times, 0.99)
    );
    let worst = pct(&mut times, 1.0);
    check("slowest click", worst, 1.0);

    // Snapping: a 200 x 150 box dragged to random places, snapping to the grid and to
    // the edges and centres of the other objects. This runs on every mouse move.
    println!("snap (2,000 random box positions, grid + objects):");
    let mut cfg = SnapConfig {
        grid: Some(10.0),
        objects: true,
        tol: 6.0,
        region: None,
    };
    let none = std::collections::HashSet::new();
    let mut times = Vec::new();
    let mut snapped = 0;
    for _ in 0..2000 {
        let (x, y) = (rng.f() * 6000.0, rng.f() * 4000.0);
        let b = Rect::new(x, y, x + 200.0, y + 150.0);
        // The visible part of the page: about a 1920 x 1080 window around the box.
        cfg.region = Some(Rect::new(x - 860.0, y - 465.0, x + 1060.0, y + 615.0));
        let t = Instant::now();
        let r = snap_box(&ed.doc, b, &cfg, &none);
        times.push(ms(t));
        snapped += (r.guide_x.is_some() || r.guide_y.is_some()) as usize;
    }
    println!("  snapped={snapped}/2000");
    println!(
        "  p50={:.4} ms p99={:.4}",
        pct(&mut times, 0.5),
        pct(&mut times, 0.99)
    );
    let worst = pct(&mut times, 1.0);
    check("slowest snap", worst, 2.0);

    // Undo / redo of single edits.
    println!("undo/redo (single edits):");
    for _ in 0..1000 {
        let id = ids[(rng.next() % ids.len() as u64) as usize];
        let transform = Affine::translate((rng.f() * 6000.0, rng.f() * 4000.0));
        ed.exec(Command::SetTransform { id, transform }).unwrap();
    }
    let mut undo_t = Vec::new();
    let mut redo_t = Vec::new();
    while ed.can_undo() && undo_t.len() < 1000 {
        let t = Instant::now();
        ed.undo().unwrap();
        undo_t.push(ms(t));
    }
    while ed.can_redo() {
        let t = Instant::now();
        ed.redo().unwrap();
        redo_t.push(ms(t));
    }
    println!("  steps undone/redone: {}/{}", undo_t.len(), redo_t.len());
    check("slowest undo", pct(&mut undo_t, 1.0), 10.0);
    check("slowest redo", pct(&mut redo_t, 1.0), 10.0);

    // One undo step that touches 1,000 objects.
    println!("undo/redo (move 1,000 objects as one step):");
    let batch: Vec<Command> = ids[..1000.min(ids.len())]
        .iter()
        .map(|id| Command::SetTransform {
            id: *id,
            transform: Affine::translate((10.0, 10.0)),
        })
        .collect();
    let t = Instant::now();
    ed.exec(Command::Batch(batch)).unwrap();
    check("apply", ms(t), 16.0);
    let t = Instant::now();
    ed.undo().unwrap();
    check("undo", ms(t), 10.0);
    let t = Instant::now();
    ed.redo().unwrap();
    check("redo", ms(t), 10.0);

    ed.doc
        .check_invariants()
        .expect("document invariants after benchmark");
    if !ok {
        std::process::exit(1);
    }
}
