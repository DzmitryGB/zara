use kurbo::{BezPath, Vec2};
use zara_doc::boolean::BoolOp;
use zara_doc::nodes::NodeRef;
use zara_doc::*;

fn add(ed: &mut Editor, kind: Kind, t: Transparency) -> ObjId {
    let layer = ed.doc.roots()[0];
    let id = ed.doc.alloc_id();
    let style = Style {
        transparency: t,
        ..Style::fill([200, 30, 30, 255])
    };
    let n = Node::new(id, kind).with_style(style);
    let index = ed.doc.node(layer).unwrap().kind.children().len();
    ed.exec(Command::Add {
        parent: Some(layer),
        index,
        subtree: SubTree::single(n),
    })
    .unwrap();
    id
}

fn rect(w: f64) -> Kind {
    Kind::Rect {
        w,
        h: w,
        radius: 0.0,
    }
}

fn tr(ed: &Editor, id: ObjId) -> Transparency {
    ed.doc.node(id).unwrap().style.transparency
}

const ALL: [Transparency; 4] = [
    Transparency::None,
    Transparency::Flat { value: 0.25 },
    Transparency::Linear {
        start: 0.1,
        end: 0.9,
        angle: 45.0,
    },
    Transparency::Radial {
        start: 0.0,
        end: 1.0,
    },
];

#[test]
fn a_style_without_transparency_writes_nothing_and_old_files_still_load() {
    let plain = serde_json::to_string(&Style::fill([1, 2, 3, 255])).unwrap();
    assert!(!plain.contains("transparency"), "{plain}");
    // A style as older versions wrote it.
    let old: Style = serde_json::from_str(&plain).unwrap();
    assert_eq!(old.transparency, Transparency::None);
    let old: Style = serde_json::from_str(r#"{"fill":null,"stroke":null}"#).unwrap();
    assert_eq!(old, Style::default());
    for t in ALL {
        let s = Style {
            transparency: t,
            ..Style::fill([1, 2, 3, 255])
        };
        let back: Style = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s, "{t:?}");
    }
}

#[test]
fn values_are_forced_into_range_and_junk_counts_as_solid() {
    let s = Transparency::Linear {
        start: -2.0,
        end: 7.0,
        angle: f64::NAN,
    }
    .sanitized();
    assert_eq!(
        s,
        Transparency::Linear {
            start: 0.0,
            end: 1.0,
            angle: 0.0
        }
    );
    let s = Transparency::Flat { value: f64::NAN }.sanitized();
    assert_eq!(s, Transparency::Flat { value: 0.0 });
    assert_eq!(
        Transparency::Radial {
            start: 0.3,
            end: 0.6
        }
        .sanitized(),
        Transparency::Radial {
            start: 0.3,
            end: 0.6
        }
    );
}

#[test]
fn swapping_exchanges_start_and_end_and_leaves_the_rest_alone() {
    assert_eq!(
        Transparency::Linear {
            start: 0.1,
            end: 0.8,
            angle: 30.0
        }
        .swapped(),
        Transparency::Linear {
            start: 0.8,
            end: 0.1,
            angle: 30.0
        }
    );
    assert_eq!(
        Transparency::Radial {
            start: 0.0,
            end: 1.0
        }
        .swapped(),
        Transparency::Radial {
            start: 1.0,
            end: 0.0
        }
    );
    assert_eq!(
        Transparency::Flat { value: 0.4 }.swapped(),
        Transparency::Flat { value: 0.4 }
    );
    assert_eq!(Transparency::None.swapped(), Transparency::None);
    for t in ALL {
        assert_eq!(t.swapped().swapped(), t);
    }
}

#[test]
fn solid_means_it_would_look_the_same_as_none() {
    assert!(Transparency::None.is_solid());
    assert!(Transparency::Flat { value: 0.0 }.is_solid());
    assert!(!Transparency::Flat { value: 0.01 }.is_solid());
    assert!(Transparency::Linear {
        start: 0.0,
        end: 0.0,
        angle: 10.0
    }
    .is_solid());
    assert!(!Transparency::Linear {
        start: 0.0,
        end: 0.2,
        angle: 10.0
    }
    .is_solid());
    assert!(!Transparency::Radial {
        start: 0.5,
        end: 0.0
    }
    .is_solid());
}

#[test]
fn setting_it_on_a_selection_is_one_undo_step_even_as_a_slider_moves() {
    let mut ed = Editor::new();
    let a = add(&mut ed, rect(10.0), Transparency::None);
    let b = add(&mut ed, rect(20.0), Transparency::Flat { value: 0.5 });
    ed.seal();
    let key = 0x7472_616e;
    for v in [0.1, 0.2, 0.35, 0.6] {
        let cmd = ed.doc.restyle_command(&[a, b], |s| {
            s.transparency = Transparency::Flat { value: v }
        });
        ed.exec_merging(cmd, key).unwrap();
    }
    assert_eq!(tr(&ed, a), Transparency::Flat { value: 0.6 });
    assert_eq!(tr(&ed, b), Transparency::Flat { value: 0.6 });
    ed.undo().unwrap();
    assert_eq!(
        tr(&ed, a),
        Transparency::None,
        "the whole drag undoes at once"
    );
    assert_eq!(tr(&ed, b), Transparency::Flat { value: 0.5 });
    ed.redo().unwrap();
    assert_eq!(tr(&ed, a), Transparency::Flat { value: 0.6 });
}

#[test]
fn it_survives_saving_and_loading() {
    let mut ed = Editor::new();
    let ids: Vec<_> = ALL.iter().map(|t| add(&mut ed, rect(10.0), *t)).collect();
    let mut bytes = Vec::new();
    ed.doc.save(&mut bytes).unwrap();
    let doc = Document::load(&bytes[..]).unwrap();
    for (id, t) in ids.iter().zip(ALL) {
        assert_eq!(doc.node(*id).unwrap().style.transparency, t);
    }
}

#[test]
fn it_follows_a_shape_through_break_boolean_and_copy_paste() {
    let t = Transparency::Linear {
        start: 0.0,
        end: 0.7,
        angle: 0.0,
    };
    // Break: both pieces keep it.
    let mut ed = Editor::new();
    let mut open = BezPath::new();
    open.move_to((0.0, 0.0));
    open.line_to((10.0, 0.0));
    open.line_to((20.0, 5.0));
    open.line_to((30.0, 0.0));
    let id = add(&mut ed, Kind::Path(open), t);
    let (second, _) = ed.break_path(id, NodeRef { sub: 0, idx: 2 }).unwrap();
    assert_eq!(tr(&ed, id), t);
    assert_eq!(tr(&ed, second.unwrap()), t);
    // Boolean: the result takes the bottom shape's style, transparency included.
    let mut ed = Editor::new();
    let bottom = add(&mut ed, rect(50.0), t);
    let top = add(&mut ed, rect(30.0), Transparency::Flat { value: 0.9 });
    let (result, _) = ed.boolean_op(&[bottom, top], BoolOp::Union).unwrap();
    assert_eq!(tr(&ed, result), t);
    // Copy and paste.
    let mut ed = Editor::new();
    let src = add(&mut ed, rect(10.0), t);
    let clip = Clip::copy(&ed.doc, &[src]).unwrap();
    let clip = Clip::from_json(&clip.to_json()).unwrap();
    let layer = ed.doc.roots()[0];
    let (pasted, _) = ed.paste_clip(&clip, layer, Vec2::new(5.0, 5.0)).unwrap();
    assert_eq!(tr(&ed, pasted[0]), t);
}

// ---- from document to renderer ----

mod scene {
    use kurbo::{Affine, Point, Rect};
    use zara_doc::*;
    use zara_render::{
        Alpha, Generation, Renderer, Scene, TileBuf, TileKey, TileRequest, VelloCpuRenderer,
    };

    fn pt(a: Alpha) -> (Point, Point, f32, f32) {
        match a {
            Alpha::Linear { p0, p1, a0, a1 } => (p0, p1, a0, a1),
            other => panic!("expected linear, got {other:?}"),
        }
    }

    fn close(a: Point, x: f64, y: f64) -> bool {
        (a.x - x).abs() < 1e-9 && (a.y - y).abs() < 1e-9
    }

    #[test]
    fn solid_and_none_resolve_to_nothing() {
        let r = Rect::new(0.0, 0.0, 100.0, 50.0);
        assert!(resolve_transparency(Transparency::None, r).is_none());
        assert!(resolve_transparency(Transparency::Flat { value: 0.0 }, r).is_none());
        assert!(resolve_transparency(
            Transparency::Linear {
                start: 0.0,
                end: 0.0,
                angle: 5.0
            },
            r
        )
        .is_none());
    }

    #[test]
    fn flat_turns_transparency_into_opacity() {
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert_eq!(
            resolve_transparency(Transparency::Flat { value: 0.25 }, r),
            Some(Alpha::Flat(0.75))
        );
        assert_eq!(
            resolve_transparency(Transparency::Flat { value: 1.0 }, r),
            Some(Alpha::Flat(0.0))
        );
    }

    #[test]
    fn a_linear_gradient_spans_the_box_along_its_angle() {
        let r = Rect::new(10.0, 20.0, 110.0, 70.0); // 100 x 50, middle at (60, 45)
        let t = |angle| Transparency::Linear {
            start: 0.2,
            end: 0.8,
            angle,
        };
        // Left to right: from the left edge to the right edge through the middle.
        let (p0, p1, a0, a1) = pt(resolve_transparency(t(0.0), r).unwrap());
        assert!(
            close(p0, 10.0, 45.0) && close(p1, 110.0, 45.0),
            "{p0:?} {p1:?}"
        );
        assert!(
            (a0 - 0.8).abs() < 1e-6 && (a1 - 0.2).abs() < 1e-6,
            "opacity is one minus transparency"
        );
        // Top to bottom.
        let (p0, p1, ..) = pt(resolve_transparency(t(90.0), r).unwrap());
        assert!(
            close(p0, 60.0, 20.0) && close(p1, 60.0, 70.0),
            "{p0:?} {p1:?}"
        );
        // Diagonal: long enough that the far corners get the full start and end values.
        let (p0, p1, ..) = pt(resolve_transparency(t(45.0), r).unwrap());
        let d = (p1 - p0).hypot();
        let half = 0.5 * (100.0 + 50.0) * std::f64::consts::FRAC_1_SQRT_2;
        assert!((d - 2.0 * half).abs() < 1e-9, "{d}");
        assert!(close(
            Point::new((p0.x + p1.x) / 2.0, (p0.y + p1.y) / 2.0),
            60.0,
            45.0
        ));
        // A swap reverses the direction of the values, not the line's place.
        let s = resolve_transparency(t(0.0).swapped(), r).unwrap();
        let (_, _, b0, b1) = pt(s);
        assert!((b0 - 0.2).abs() < 1e-6 && (b1 - 0.8).abs() < 1e-6);
    }

    #[test]
    fn a_radial_gradient_is_the_ellipse_that_fits_the_box() {
        let r = Rect::new(0.0, 0.0, 200.0, 80.0);
        match resolve_transparency(
            Transparency::Radial {
                start: 0.0,
                end: 1.0,
            },
            r,
        )
        .unwrap()
        {
            Alpha::Radial {
                center,
                rx,
                ry,
                a0,
                a1,
            } => {
                assert!(close(center, 100.0, 40.0));
                assert_eq!((rx, ry), (100.0, 40.0));
                assert_eq!((a0, a1), (1.0, 0.0));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_box_with_no_extent_falls_back_to_the_average_instead_of_breaking() {
        let line = Rect::new(0.0, 0.0, 100.0, 0.0);
        let radial = resolve_transparency(
            Transparency::Radial {
                start: 0.0,
                end: 1.0,
            },
            line,
        );
        assert_eq!(radial, Some(Alpha::Flat(0.5)));
        let vertical = resolve_transparency(
            Transparency::Linear {
                start: 0.0,
                end: 1.0,
                angle: 90.0,
            },
            line,
        );
        assert_eq!(vertical, Some(Alpha::Flat(0.5)));
    }

    fn render(ed: &Editor, x: i32, y: i32) -> Vec<u8> {
        let scene: Scene = build_scene(&ed.doc);
        let g = Generation::new();
        let mut buf = TileBuf::new();
        let req = TileRequest::new(
            TileKey {
                zoom_level: 0,
                x,
                y,
            },
            1.0,
        );
        VelloCpuRenderer::new()
            .render_tile(&scene, &req, &g.token(), &mut buf)
            .unwrap();
        buf.rgba
    }

    fn px(rgba: &[u8], x: usize, y: usize) -> [u8; 4] {
        let i = (y * 256 + x) * 4;
        rgba[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn a_gradient_turns_and_scales_with_the_group_the_shape_is_in() {
        let mut ed = Editor::new();
        let layer = ed.doc.roots()[0];
        // A group turned a quarter turn and scaled 2x about the point (150, 150).
        let gid = ed.doc.alloc_id();
        let t = Affine::translate((150.0, 150.0))
            * Affine::rotate(std::f64::consts::FRAC_PI_2)
            * Affine::scale(2.0)
            * Affine::translate((-25.0, -25.0));
        ed.exec(Command::Add {
            parent: Some(layer),
            index: 0,
            subtree: SubTree::single(
                Node::new(gid, Kind::Group { children: vec![] }).with_transform(t),
            ),
        })
        .unwrap();
        // A 50x50 red square, fully solid at its left edge and clear at its right edge.
        let id = ed.doc.alloc_id();
        let style = Style {
            transparency: Transparency::Linear {
                start: 0.0,
                end: 1.0,
                angle: 0.0,
            },
            ..Style::fill([255, 0, 0, 255])
        };
        ed.exec(Command::Add {
            parent: Some(gid),
            index: 0,
            subtree: SubTree::single(
                Node::new(
                    id,
                    Kind::Rect {
                        w: 50.0,
                        h: 50.0,
                        radius: 0.0,
                    },
                )
                .with_style(style),
            ),
        })
        .unwrap();
        let rgba = render(&ed, 0, 0);
        // The square now covers (100..200, 100..200). Its left edge points up: the top is red,
        // the bottom is clear, the middle is half way.
        let top = px(&rgba, 150, 105);
        let mid = px(&rgba, 150, 150);
        let bottom = px(&rgba, 150, 195);
        assert!(top[1] < 40, "{top:?}");
        assert!(bottom[1] > 215, "{bottom:?}");
        assert!((mid[1] as i32 - 128).abs() < 14, "{mid:?}");
    }
}

mod modes {
    use zara_doc::{Transparency as T, TransparencyMode as M};

    #[test]
    fn the_accessors_read_each_kind() {
        let lin = T::Linear {
            start: 0.1,
            end: 0.7,
            angle: 30.0,
        };
        assert_eq!(
            (lin.mode(), lin.start(), lin.end(), lin.angle()),
            (M::Linear, 0.1, 0.7, 30.0)
        );
        let rad = T::Radial {
            start: 0.2,
            end: 0.9,
        };
        assert_eq!(
            (rad.mode(), rad.start(), rad.end(), rad.angle()),
            (M::Radial, 0.2, 0.9, 0.0)
        );
        let flat = T::Flat { value: 0.4 };
        assert_eq!((flat.mode(), flat.start(), flat.end()), (M::Flat, 0.4, 0.4));
        assert_eq!(
            (T::None.mode(), T::None.start(), T::None.end()),
            (M::None, 0.0, 0.0)
        );
    }

    #[test]
    fn switching_kind_keeps_what_carries_over() {
        // From none: flat is half see-through, gradients fade from solid to invisible.
        assert_eq!(T::None.to_mode(M::Flat), T::Flat { value: 0.5 });
        assert_eq!(
            T::None.to_mode(M::Linear),
            T::Linear {
                start: 0.0,
                end: 1.0,
                angle: 0.0
            }
        );
        assert_eq!(
            T::None.to_mode(M::Radial),
            T::Radial {
                start: 0.0,
                end: 1.0
            }
        );
        // Flat to a gradient starts at the flat value and fades the other way, so it shows.
        assert_eq!(
            T::Flat { value: 0.2 }.to_mode(M::Linear),
            T::Linear {
                start: 0.2,
                end: 1.0,
                angle: 0.0
            }
        );
        assert_eq!(
            T::Flat { value: 0.8 }.to_mode(M::Radial),
            T::Radial {
                start: 0.8,
                end: 0.0
            }
        );
        // A gradient to flat keeps its start; linear and radial keep their values and swap.
        assert_eq!(
            T::Linear {
                start: 0.3,
                end: 0.9,
                angle: 45.0
            }
            .to_mode(M::Flat),
            T::Flat { value: 0.3 }
        );
        assert_eq!(
            T::Linear {
                start: 0.3,
                end: 0.9,
                angle: 45.0
            }
            .to_mode(M::Radial),
            T::Radial {
                start: 0.3,
                end: 0.9
            }
        );
        assert_eq!(
            T::Radial {
                start: 0.3,
                end: 0.9
            }
            .to_mode(M::Linear),
            T::Linear {
                start: 0.3,
                end: 0.9,
                angle: 0.0
            }
        );
        // Anything to none, and the same kind again is a no-op.
        assert_eq!(
            T::Radial {
                start: 0.3,
                end: 0.9
            }
            .to_mode(M::None),
            T::None
        );
        let same = T::Linear {
            start: 0.3,
            end: 0.9,
            angle: 45.0,
        };
        assert_eq!(same.to_mode(M::Linear), same);
        // Every route ends on the kind that was asked for.
        for from in [
            T::None,
            T::Flat { value: 0.5 },
            T::Linear {
                start: 0.0,
                end: 1.0,
                angle: 5.0,
            },
            T::Radial {
                start: 1.0,
                end: 0.0,
            },
        ] {
            for to in [M::None, M::Flat, M::Linear, M::Radial] {
                assert_eq!(from.to_mode(to).mode(), to, "{from:?} -> {to:?}");
            }
        }
    }

    #[test]
    fn setting_a_value_changes_only_that_value_and_stays_in_range() {
        let lin = T::Linear {
            start: 0.1,
            end: 0.7,
            angle: 30.0,
        };
        assert_eq!(
            lin.with_start(0.4),
            T::Linear {
                start: 0.4,
                end: 0.7,
                angle: 30.0
            }
        );
        assert_eq!(
            lin.with_end(0.2),
            T::Linear {
                start: 0.1,
                end: 0.2,
                angle: 30.0
            }
        );
        assert_eq!(
            lin.with_angle(400.0),
            T::Linear {
                start: 0.1,
                end: 0.7,
                angle: 40.0
            }
        );
        assert_eq!(
            lin.with_angle(-90.0),
            T::Linear {
                start: 0.1,
                end: 0.7,
                angle: 270.0
            }
        );
        assert_eq!(lin.with_start(5.0).start(), 1.0);
        assert_eq!(lin.with_end(-5.0).end(), 0.0);
        assert_eq!(lin.with_start(f64::NAN).start(), 0.0);
        assert_eq!(
            T::Flat { value: 0.5 }.with_start(0.25),
            T::Flat { value: 0.25 }
        );
        assert_eq!(
            T::Radial {
                start: 0.0,
                end: 1.0
            }
            .with_end(0.5),
            T::Radial {
                start: 0.0,
                end: 0.5
            }
        );
        // Things that do not apply leave the value alone.
        assert_eq!(T::None.with_start(0.5), T::None);
        assert_eq!(T::Flat { value: 0.5 }.with_end(0.1), T::Flat { value: 0.5 });
        assert_eq!(
            T::Radial {
                start: 0.0,
                end: 1.0
            }
            .with_angle(90.0),
            T::Radial {
                start: 0.0,
                end: 1.0
            }
        );
    }
}
