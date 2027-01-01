//! 回り込みの辺（阻まれる棒が、阻む棒の終わりより前に始まる辺）の束ね・幹のずらし・強調。
//! 設計書 docs/design/dep-routing.md の 3.6 にあたる。

use koyori_arc_core::{
    build_display_list_with_rows, render_canvas_commands, render_svg, ChartOptions, DisplayList,
    GanttDep, GanttGraph, GanttRow, GanttTask, LayerKind, PathSemantic, Primitive,
};

fn s(json: &str) -> Option<String> {
    Some(json.to_string())
}

/// A long blocker `p` (6/1–6/10) above three tasks that start before it ends
/// (`q`, `r`, `s`) and one that starts after (`u`); a second blocker `o`
/// whose bar ends on the same day as `p`'s, above `t`, which starts before it
/// ends.
const TASKS: &str = r#"[
  {"id":"p","title":"P","progress_pct":50,"start":"2026-06-01","end":"2026-06-10"},
  {"id":"o","title":"O","progress_pct":0,"start":"2026-06-05","end":"2026-06-10"},
  {"id":"q","title":"Q","progress_pct":0,"start":"2026-06-02","end":"2026-06-06"},
  {"id":"r","title":"R","progress_pct":0,"start":"2026-06-03","end":"2026-06-07"},
  {"id":"s","title":"S","progress_pct":0,"start":"2026-06-04","end":"2026-06-08"},
  {"id":"t","title":"T","progress_pct":0,"start":"2026-06-06","end":"2026-06-09"},
  {"id":"u","title":"U","progress_pct":0,"start":"2026-06-13","end":"2026-06-15"}
]"#;
const ROWS: &str = r#"[{"kind":"task","task_id":"p"},{"kind":"task","task_id":"o"},
  {"kind":"task","task_id":"q"},{"kind":"task","task_id":"r"},
  {"kind":"task","task_id":"s"},{"kind":"task","task_id":"t"},
  {"kind":"task","task_id":"u"}]"#;

fn list(deps_json: &str, options: ChartOptions) -> DisplayList {
    let tasks: Vec<GanttTask> = serde_json::from_str(TASKS).unwrap();
    let rows: Vec<GanttRow> = serde_json::from_str(ROWS).unwrap();
    let epoch = tasks.iter().map(|t| t.start).min().unwrap();
    let deps: Vec<GanttDep> = serde_json::from_str(deps_json).unwrap();
    let graph = GanttGraph { tasks, deps };
    build_display_list_with_rows(&graph, Some(&rows), epoch, &options)
}

fn link_paths(list: &DisplayList) -> Vec<(String, PathSemantic, f64)> {
    list.layers
        .iter()
        .filter(|l| matches!(l.kind, LayerKind::DependencyLinks | LayerKind::Dependencies))
        .flat_map(|l| l.primitives.iter())
        .filter_map(|p| match p {
            Primitive::Path(p) | Primitive::FlatPath(p) => {
                Some((p.d.clone(), p.semantic, p.stroke_width))
            }
            _ => None,
        })
        .collect()
}

/// The x a path starts at: the top of its trunk.
fn trunk_x(d: &str) -> f64 {
    let mut it = d.split_whitespace();
    assert_eq!(it.next(), Some("M"));
    it.next().unwrap().parse().unwrap()
}

/// The arrow heads in a path. Every branch and every head starts with a
/// move; a branch turns (`Q`), a head does not.
fn heads(d: &str) -> usize {
    d.split(" M ")
        .skip(1)
        .filter(|part| !part.contains(" Q "))
        .count()
}

const DETOURS: &str = r#"[
  {"blocker_task_id":"p","blocked_task_id":"q","state":"normal"},
  {"blocker_task_id":"p","blocked_task_id":"r","state":"normal"},
  {"blocker_task_id":"p","blocked_task_id":"s","state":"normal"}
]"#;

#[test]
fn detours_leaving_one_blocker_share_one_trunk() {
    let paths = link_paths(&list(DETOURS, ChartOptions::default()));
    assert_eq!(paths.len(), 1, "one path for the three detours: {paths:?}");
    let d = &paths[0].0;
    let x = trunk_x(d);
    // Each branch turns off the trunk at its row's border, runs back left of
    // its bar and turns into the bar's head: three rounded turns a branch.
    assert_eq!(d.matches(" Q ").count(), 9, "{d}");
    assert_eq!(heads(d), 3, "{d}");
    let xs: Vec<f64> = d
        .split_whitespace()
        .filter_map(|t| t.parse().ok())
        .step_by(2)
        .collect();
    assert!(
        xs.iter().any(|&v| v < x - 20.0),
        "the branches turn back left of the trunk: {d}"
    );
}

#[test]
fn a_detour_and_a_straight_edge_of_one_blocker_share_one_trunk() {
    let mixed = r#"[
      {"blocker_task_id":"p","blocked_task_id":"q","state":"normal"},
      {"blocker_task_id":"p","blocked_task_id":"r","state":"normal"},
      {"blocker_task_id":"p","blocked_task_id":"u","state":"normal"}
    ]"#;
    let paths = link_paths(&list(mixed, ChartOptions::default()));
    assert_eq!(paths.len(), 1, "{paths:?}");
    // Two branches round the border (three turns each) and one straight in
    // (one turn).
    assert_eq!(paths[0].0.matches(" Q ").count(), 7, "{}", paths[0].0);
    assert_eq!(heads(&paths[0].0), 3, "{}", paths[0].0);
}

#[test]
fn a_single_detour_keeps_its_route() {
    let one = r#"[{"blocker_task_id":"p","blocked_task_id":"q","state":"normal"}]"#;
    let paths = link_paths(&list(one, ChartOptions::default()));
    assert_eq!(paths.len(), 1);
    // The route drawn on its own: three rounded turns, one head, no move but
    // the head's.
    assert_eq!(paths[0].0.matches(" Q ").count(), 3, "{}", paths[0].0);
    assert_eq!(paths[0].0.matches(" M ").count(), 1, "{}", paths[0].0);
}

#[test]
fn a_detour_trunk_over_another_blocker_s_moves_aside_inside_its_bar() {
    // `p` and `o` end on the same day: their trunks stand at the same x, and
    // `o`'s (from `o`'s row down to `t`'s border) overlaps `p`'s (down to
    // `s`'s border). `o`'s, placed second, moves left by the gap.
    let two = r#"[
      {"blocker_task_id":"p","blocked_task_id":"q","state":"normal"},
      {"blocker_task_id":"p","blocked_task_id":"s","state":"normal"},
      {"blocker_task_id":"o","blocked_task_id":"t","state":"normal"}
    ]"#;
    let paths = link_paths(&list(two, ChartOptions::default()));
    assert_eq!(paths.len(), 2, "{paths:?}");
    let (xp, xo) = (trunk_x(&paths[0].0), trunk_x(&paths[1].0));
    assert_eq!(xp - xo, 4.0, "{paths:?}");
    // The moved single detour keeps its shape: three turns and one head.
    assert_eq!(paths[1].0.matches(" Q ").count(), 3, "{}", paths[1].0);
    // The chart is as wide as before: the trunk moved inside the bar.
    let alone = r#"[{"blocker_task_id":"p","blocked_task_id":"q","state":"normal"}]"#;
    assert_eq!(
        list(two, ChartOptions::default()).viewport.width,
        list(alone, ChartOptions::default()).viewport.width
    );
}

#[test]
fn a_highlight_splits_the_detour_trunk_by_emphasis() {
    let options = ChartOptions {
        highlight_task_id: Some("r".to_string()),
        ..Default::default()
    };
    let paths = link_paths(&list(DETOURS, options));
    // `p`-`r` is strong; `p`-`q` and `p`-`s` share a faint trunk, drawn first.
    assert_eq!(paths.len(), 2, "{paths:?}");
    assert_eq!(paths[0].1, PathSemantic::DimmedDependencyArrow);
    assert_eq!(paths[0].2, 1.5);
    assert_eq!(heads(&paths[0].0), 2, "{}", paths[0].0);
    assert_eq!(paths[1].1, PathSemantic::DependencyArrow);
    assert_eq!(paths[1].2, 2.5);

    // A highlighted blocker draws its whole bundle strong, as one path.
    let options = ChartOptions {
        highlight_task_id: Some("p".to_string()),
        ..Default::default()
    };
    let paths = link_paths(&list(DETOURS, options));
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert_eq!(paths[0].1, PathSemantic::DependencyArrow);
    assert_eq!(paths[0].2, 2.5);
}

#[test]
fn svg_and_canvas_draw_the_same_detour_bundle() {
    let svg = render_svg(TASKS, DETOURS, None, s(ROWS));
    let canvas = render_canvas_commands(TASKS, DETOURS, None, s(ROWS));
    let d = link_paths(&list(DETOURS, ChartOptions::default()))
        .remove(0)
        .0;
    assert!(svg.contains(&format!(r#"d="{d}""#)), "{svg}");
    let canvas: serde_json::Value = serde_json::from_str(&canvas).unwrap();
    let drawn: Vec<&str> = canvas["ops"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|op| op.as_object()?.values().next()?.get("d")?.as_str())
        .collect();
    assert!(drawn.contains(&d.as_str()), "{drawn:?}");
}

#[test]
fn every_point_of_a_detour_bundle_stays_inside_the_chart() {
    for id in [None, Some("p"), Some("r")] {
        let options = ChartOptions {
            highlight_task_id: id.map(str::to_string),
            ..Default::default()
        };
        let l = list(DETOURS, options);
        let w = l.viewport.width;
        for (d, _, _) in link_paths(&l) {
            let nums: Vec<f64> = d
                .split_whitespace()
                .filter_map(|t| t.parse().ok())
                .collect();
            for x in nums.iter().step_by(2) {
                assert!(*x >= 0.0 && *x <= w, "{x} outside 0..{w}: {d}");
            }
        }
    }
}

// 強弱の階層（dep_emphasis）と表示の絞り（dep_filter）。設計書の 3.7 と 3.8 にあたる。

/// One edge in each state from `p`, and a plain edge (no state) from `o`.
const STATES: &str = r#"[
  {"blocker_task_id":"p","blocked_task_id":"q","state":"normal"},
  {"blocker_task_id":"p","blocked_task_id":"r","state":"delayed","note":"P 待ち"},
  {"blocker_task_id":"p","blocked_task_id":"s","state":"done"},
  {"blocker_task_id":"o","blocked_task_id":"t"}
]"#;

fn with(emphasis: &str, filter: &str, highlight: Option<&str>) -> String {
    let mut options = format!(r#"{{"dep_emphasis":"{emphasis}","dep_filter":"{filter}""#);
    if let Some(id) = highlight {
        options.push_str(&format!(r#","highlight_task_id":"{id}""#));
    }
    options.push('}');
    options
}

fn svg_paths(svg: &str) -> Vec<&str> {
    svg.split("<path ")
        .skip(1)
        .map(|p| p.split("/>").next().unwrap())
        .collect()
}

#[test]
fn flat_weighting_is_the_default() {
    let plain = render_svg(TASKS, STATES, None, s(ROWS));
    let flat = render_svg(TASKS, STATES, s(&with("flat", "all", None)), s(ROWS));
    assert_eq!(plain, flat);
    assert!(!plain.contains("stroke-opacity"), "{plain}");
}

#[test]
fn tiered_weighting_draws_the_delayed_edge_dark_and_the_open_ones_faint() {
    let svg = render_svg(TASKS, STATES, s(&with("tiered", "all", None)), s(ROWS));
    let paths = svg_paths(&svg);
    let dashed: Vec<&&str> = paths
        .iter()
        .filter(|p| p.contains("stroke-dasharray"))
        .collect();
    assert_eq!(dashed.len(), 1, "{svg}");
    // The delayed edge: dashed, 2px, opaque.
    assert!(dashed[0].contains(r#"stroke-width="2""#), "{}", dashed[0]);
    assert!(!dashed[0].contains("stroke-opacity"), "{}", dashed[0]);
    // The open edges (the normal one and the plain one): 1px at 0.7 (`DEP_MUTED_OPACITY`).
    let muted: Vec<&&str> = paths
        .iter()
        .filter(|p| p.contains(r#"stroke-opacity="0.7""#))
        .collect();
    assert_eq!(muted.len(), 2, "{svg}");
    assert!(muted.iter().all(|p| p.contains(r#"stroke-width="1""#)));
    // The done edge as it is: 1.5px, opaque, in its own colour.
    let flat = render_svg(TASKS, STATES, None, s(ROWS));
    let done = |svg: &str| {
        svg_paths(svg)
            .into_iter()
            .filter(|p| p.contains(r#"stroke-width="1.5""#) && !p.contains("stroke-opacity"))
            .count()
    };
    assert_eq!(done(&svg), 1, "{svg}");
    assert!(done(&flat) >= 1);
}

#[test]
fn a_highlight_weighs_over_the_tiers() {
    let tiered = render_svg(TASKS, STATES, s(&with("tiered", "all", Some("q"))), s(ROWS));
    let flat = render_svg(TASKS, STATES, s(&with("flat", "all", Some("q"))), s(ROWS));
    assert_eq!(
        tiered, flat,
        "with a highlight the weighting changes nothing"
    );
    assert!(!tiered.contains(r#"stroke-opacity="0.7""#));
}

#[test]
fn tiered_weighting_reaches_canvas_with_the_same_alpha() {
    let canvas: serde_json::Value = serde_json::from_str(&render_canvas_commands(
        TASKS,
        STATES,
        s(&with("tiered", "all", None)),
        s(ROWS),
    ))
    .unwrap();
    let alphas: Vec<f64> = canvas["ops"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|op| op.get("StrokePathAlpha")?["alpha"].as_f64())
        .collect();
    assert_eq!(alphas, vec![0.7, 0.7], "{canvas}");
}

#[test]
fn the_filter_draws_all_or_the_delayed_or_the_selected_edges() {
    let count = |options: String| svg_paths(&render_svg(TASKS, STATES, s(&options), s(ROWS))).len();
    assert_eq!(count(with("flat", "all", None)), 4);
    assert_eq!(count(with("flat", "delayed", None)), 1);
    // `p` blocks three; `o` blocks `t` alone.
    assert_eq!(count(with("flat", "selected", Some("p"))), 3);
    assert_eq!(count(with("flat", "selected", Some("t"))), 1);
    // Nothing selected, or a task the chart does not have: no edges.
    assert_eq!(count(with("flat", "selected", None)), 0);
    assert_eq!(count(with("flat", "selected", Some("no-such-task"))), 0);
}

#[test]
fn the_filter_changes_nothing_outside_the_edge_layers() {
    let outside = |filter: &str, highlight: Option<&str>| {
        let options = ChartOptions {
            dep_filter: match filter {
                "delayed" => koyori_arc_core::DepFilter::Delayed,
                "selected" => koyori_arc_core::DepFilter::Selected,
                _ => koyori_arc_core::DepFilter::All,
            },
            highlight_task_id: highlight.map(str::to_string),
            ..Default::default()
        };
        let mut l = list(STATES, options);
        l.layers.retain(|layer| {
            !matches!(
                layer.kind,
                LayerKind::DependencyLinks | LayerKind::Dependencies | LayerKind::Notes
            )
        });
        // The counts of what is drawn follow the edges drawn; everything else
        // (size, bars, labels) stays.
        let mut v = serde_json::to_value(&l).unwrap();
        fn drop_counts(v: &mut serde_json::Value) {
            match v {
                serde_json::Value::Object(map) => {
                    map.remove("primitive_count");
                    map.remove("element_count_estimate");
                    map.values_mut().for_each(drop_counts);
                }
                serde_json::Value::Array(items) => items.iter_mut().for_each(drop_counts),
                _ => {}
            }
        }
        drop_counts(&mut v);
        v.to_string()
    };
    let all = outside("all", None);
    assert_eq!(outside("delayed", None), all);
    assert_eq!(outside("selected", None), all);
}

#[test]
fn unknown_weighting_or_filter_is_refused() {
    for (options, mentions) in [
        (r#"{"dep_emphasis":"loud"}"#, "dep_emphasis"),
        (r#"{"dep_filter":"some"}"#, "dep_filter"),
        (r#"{"dep_filter":3}"#, "dep_filter"),
    ] {
        let err =
            koyori_arc_core::render_svg_error(TASKS, STATES, s(options), s(ROWS)).expect("refused");
        assert!(err.contains(mentions), "{err}");
    }
}
