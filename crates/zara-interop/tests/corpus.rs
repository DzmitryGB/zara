//! Import real SVG files and compare each against resvg. By default it samples icons from
//! /usr/share/icons (skipped if there are none); point `ZARA_SVG_CORPUS` at other directories
//! (separated by `:`) and raise `ZARA_SVG_MAX` to run more files (default 120, 0 = all).

mod common;

use std::path::{Path, PathBuf};

use common::*;

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect(&p, out);
        } else if p.extension().is_some_and(|e| e == "svg") {
            out.push(p);
        }
    }
}

#[test]
fn real_svgs_import_and_look_the_same_as_resvg() {
    let dirs = std::env::var("ZARA_SVG_CORPUS").unwrap_or_else(|_| "/usr/share/icons".to_string());
    let mut files = Vec::new();
    for d in dirs.split(':') {
        collect(Path::new(d), &mut files);
    }
    if files.is_empty() {
        println!("no SVG files under {dirs}; nothing to check");
        return;
    }
    let max: usize = std::env::var("ZARA_SVG_MAX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(120);
    let stride = files.len().checked_div(max).unwrap_or(1).max(1); // max 0 means every file
    let picked: Vec<&PathBuf> = files.iter().step_by(stride).collect();

    let (mut ok, mut skipped, mut failed) = (0usize, 0usize, Vec::new());
    let mut bad: Vec<(f64, String, Vec<String>)> = Vec::new();
    let mut notes: std::collections::BTreeMap<String, usize> = Default::default();
    let mut total_diff = 0.0;
    for path in &picked {
        let data = std::fs::read(path).unwrap();
        let name = path
            .strip_prefix("/usr/share/icons")
            .unwrap_or(path)
            .display()
            .to_string();
        let imp = match import_bytes(&data) {
            Ok(i) => i,
            Err(e) => {
                // If resvg cannot make a picture of it either, there is nothing to import.
                if render_svg(&data, 16, 16, 1.0).is_none()
                    || matches!(e, zara_interop::ImportError::Empty)
                {
                    skipped += 1;
                } else {
                    failed.push(format!("{name}: {e}"));
                }
                continue;
            }
        };
        for n in &imp.import.report.notes {
            // Strip the leading count so the same note aggregates across files.
            let key = n.split_once(": ").map_or(n.clone(), |(_, k)| k.to_string());
            *notes.entry(key).or_insert(0) += 1;
        }
        let (scale, w, h) = fit(imp.import.size, 128.0);
        let Some(theirs) = render_svg(&data, w, h, scale) else {
            skipped += 1;
            continue;
        };
        let ours = render_doc(&imp.ed, w, h, scale);
        let d = diff(&ours, &theirs, 48);
        let frac = if d.ink == 0 {
            0.0
        } else {
            d.differ as f64 / d.ink as f64
        };
        total_diff += frac;
        if frac > 0.02 {
            bad.push((frac, name, imp.import.report.notes.clone()));
        } else {
            ok += 1;
        }
    }
    bad.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    let n = picked.len();
    println!(
        "{n} files: {ok} match, {} differ, {skipped} skipped, {} failed to import; mean differing share {:.3}%",
        bad.len(),
        failed.len(),
        100.0 * total_diff / (ok + bad.len()).max(1) as f64
    );
    let unexplained: Vec<&(f64, String, Vec<String>)> =
        bad.iter().filter(|b| b.2.is_empty()).collect();
    for (f, name, why) in bad.iter().take(40) {
        println!("  differs {:5.1}%  {name}  [{}]", f * 100.0, why.join("; "));
    }
    println!(
        "{} differing files have no note explaining them",
        unexplained.len()
    );
    for f in &failed {
        println!("  FAILED {f}");
    }
    for (k, c) in &notes {
        println!("  note x{c}: {k}");
    }
    assert!(failed.is_empty(), "{} files failed to import", failed.len());
    assert!(
        bad.len() * 20 <= ok + bad.len(),
        "more than 5% of the files differ from resvg: {} of {}",
        bad.len(),
        ok + bad.len()
    );
}
