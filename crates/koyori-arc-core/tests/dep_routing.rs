//! 依存の辺の束ね・幹のずらし・強調。
//! 設計書 docs/design/dep-routing.md の 3 と 4 にあたる。

use koyori_arc_core::{
    build_display_list_with_rows, render_canvas_commands, render_svg, render_svg_error,
    ChartOptions, DisplayList, GanttDep, GanttGraph, GanttRow, GanttTask, LayerKind, PathSemantic,
    Primitive, CODE_PARSE_ERROR,
};

fn s(json: &str) -> Option<String> {
    Some(json.to_string())
}

/// A blocker `a` (6/1–6/5) above three blocked tasks, and a second blocker `z`
/// whose bar ends on the same day as `a`'s, above a fourth.
const TASKS: &str = r#"[
  {"id":"a","title":"A","progress_pct":50,"start":"2026-06-01","end":"2026-06-05"},
  {"id":"z","title":"Z","progress_pct":0,"start":"2026-06-03","end":"2026-06-05"},
  {"id":"b","title":"B","progress_pct":0,"start":"2026-06-08","end":"2026-06-10"},
  {"id":"c","title":"C","progress_pct":0,"start":"2026-06-09","end":"2026-06-11"},
  {"id":"d","title":"D","progress_pct":0,"start":"2026-06-10","end":"2026-06-12"},
  {"id":"e","title":"E","progress_pct":0,"start":"2026-06-10","end":"2026-06-12"}
]"#;
const ROWS: &str = r#"[{"kind":"task","task_id":"a"},{"kind":"task","task_id":"z"},
  {"kind":"task","task_id":"b"},{"kind":"task","task_id":"c"},
  {"kind":"task","task_id":"d"},{"kind":"task","task_id":"e"}]"#;

fn deps(json: &str) -> Vec<GanttDep> {
    serde_json::from_str(json).unwrap()
}

fn list(deps_json: &str, options: ChartOptions) -> DisplayList {
    let tasks: Vec<GanttTask> = serde_json::from_str(TASKS).unwrap();
    let rows: Vec<GanttRow> = serde_json::from_str(ROWS).unwrap();
    let epoch = tasks.iter().map(|t| t.start).min().unwrap();
    let graph = GanttGraph {
        tasks,
        deps: deps(deps_json),
    };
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

const FAN: &str = r#"[
  {"blocker_task_id":"a","blocked_task_id":"b","state":"normal"},
  {"blocker_task_id":"a","blocked_task_id":"c","state":"normal"},
  {"blocker_task_id":"a","blocked_task_id":"d","state":"normal"}
]"#;

#[test]
fn edges_leaving_one_blocker_share_one_trunk() {
    let paths = link_paths(&list(FAN, ChartOptions::default()));
    assert_eq!(paths.len(), 1, "one path for the three edges: {paths:?}");
    let d = &paths[0].0;
    // One trunk, then a turn and an arrow head per branch.
    assert_eq!(d.matches(" Q ").count(), 3, "{d}");
    assert_eq!(d.matches(" M ").count(), 6, "{d}");
    assert!(d.starts_with("M "), "{d}");
}

#[test]
fn a_single_edge_keeps_its_route() {
    let one = r#"[{"blocker_task_id":"a","blocked_task_id":"b","state":"normal"}]"#;
    let paths = link_paths(&list(one, ChartOptions::default()));
    assert_eq!(paths.len(), 1);
    // The route drawn before bundling: one rounded turn, one head.
    assert_eq!(paths[0].0.matches(" Q ").count(), 1);
    assert_eq!(paths[0].0.matches(" M ").count(), 1);
}

#[test]
fn edges_in_different_states_do_not_share_a_trunk() {
    let mixed = r#"[
      {"blocker_task_id":"a","blocked_task_id":"b","state":"normal"},
      {"blocker_task_id":"a","blocked_task_id":"c","state":"delayed"},
      {"blocker_task_id":"a","blocked_task_id":"d","state":"done"}
    ]"#;
    let paths = link_paths(&list(mixed, ChartOptions::default()));
    assert_eq!(paths.len(), 3, "{paths:?}");
}

#[test]
fn a_dashed_edge_does_not_share_a_trunk_with_a_solid_one_of_its_colour() {
    // With the delayed colour set to the normal one, only the dash tells the
    // two apart: a dashed trunk cannot carry a solid branch.
    let mixed = r#"[
      {"blocker_task_id":"a","blocked_task_id":"b","state":"normal"},
      {"blocker_task_id":"a","blocked_task_id":"c","state":"delayed"}
    ]"#;
    let options = s(r##"{"palette":{"Dep":"#123456","DepDelayed":"#123456"}}"##);
    let svg = render_svg(TASKS, mixed, options, s(ROWS));
    assert_eq!(svg.matches(r##"stroke="#123456""##).count(), 2, "{svg}");
    assert_eq!(svg.matches(r#"stroke-dasharray="4,3""#).count(), 1, "{svg}");
}

#[test]
fn a_trunk_over_another_blocker_s_moves_aside_inside_its_bar() {
    // `a` and `z` end on the same day: their trunks stand at the same x and
    // overlap from `z`'s row down. `z`'s, placed second, moves left by the gap.
    let two = r#"[
      {"blocker_task_id":"a","blocked_task_id":"e","state":"normal"},
      {"blocker_task_id":"z","blocked_task_id":"d","state":"normal"}
    ]"#;
    let paths = link_paths(&list(two, ChartOptions::default()));
    assert_eq!(paths.len(), 2);
    let (xa, xz) = (trunk_x(&paths[0].0), trunk_x(&paths[1].0));
    assert_eq!(xa - xz, 4.0, "{paths:?}");
    // The chart is as wide as before: the trunk moved inside the bar.
    let alone = r#"[{"blocker_task_id":"a","blocked_task_id":"e","state":"normal"}]"#;
    assert_eq!(
        list(two, ChartOptions::default()).viewport.width,
        list(alone, ChartOptions::default()).viewport.width
    );
}

#[test]
fn trunks_that_do_not_overlap_stay_put() {
    // `a`'s edge into `z` and `z`'s edge into `e` both leave near the same x,
    // but `a`'s ends at `z`'s row, where `z`'s trunk starts below `z`'s bar:
    // `a`'s edge turns back into `z`'s bar (it starts before `a` ends), so it
    // is drawn on its own and `z`'s trunk keeps its x.
    let apart = r#"[
      {"blocker_task_id":"a","blocked_task_id":"z","state":"normal"},
      {"blocker_task_id":"z","blocked_task_id":"e","state":"normal"}
    ]"#;
    let paths = link_paths(&list(apart, ChartOptions::default()));
    assert_eq!(paths.len(), 2);
    let z_alone = link_paths(&list(
        r#"[{"blocker_task_id":"z","blocked_task_id":"e","state":"normal"}]"#,
        ChartOptions::default(),
    ));
    assert_eq!(paths[1].0, z_alone[0].0);
}

#[test]
fn a_highlight_draws_its_task_s_edges_strong_and_the_rest_faint() {
    let options = ChartOptions {
        highlight_task_id: Some("c".to_string()),
        ..Default::default()
    };
    let paths = link_paths(&list(FAN, options));
    // `a`-`c` is strong; `a`-`b` and `a`-`d` share a faint trunk, drawn first.
    assert_eq!(paths.len(), 2, "{paths:?}");
    assert_eq!(paths[0].1, PathSemantic::DimmedDependencyArrow);
    assert_eq!(paths[0].2, 1.5);
    assert_eq!(paths[1].1, PathSemantic::DependencyArrow);
    assert_eq!(paths[1].2, 2.5);
}

#[test]
fn a_highlight_left_out_or_unknown_dims_nothing() {
    let plain = list(FAN, ChartOptions::default());
    for id in [None, Some("no-such-task")] {
        let options = ChartOptions {
            highlight_task_id: id.map(str::to_string),
            ..Default::default()
        };
        let other = list(FAN, options);
        assert_eq!(
            serde_json::to_string(&other).unwrap(),
            serde_json::to_string(&plain).unwrap(),
            "{id:?}"
        );
    }
}

#[test]
fn a_highlighted_task_without_edges_dims_every_edge() {
    let options = ChartOptions {
        highlight_task_id: Some("e".to_string()),
        ..Default::default()
    };
    let paths = link_paths(&list(FAN, options));
    assert!(paths
        .iter()
        .all(|p| p.1 == PathSemantic::DimmedDependencyArrow));
}

#[test]
fn a_highlight_reaches_plain_edges_too() {
    let plain = r#"[{"blocker_task_id":"a","blocked_task_id":"b"},{"blocker_task_id":"z","blocked_task_id":"d"}]"#;
    let options = ChartOptions {
        highlight_task_id: Some("d".to_string()),
        ..Default::default()
    };
    let paths = link_paths(&list(plain, options));
    assert_eq!(
        paths[0].1,
        PathSemantic::DimmedDependencyArrow,
        "faint first"
    );
    assert_eq!(paths[1].1, PathSemantic::DependencyArrow);
    assert_eq!(paths[1].2, 2.5);
}

#[test]
fn a_highlight_changes_nothing_outside_the_edge_layers() {
    let mixed = r#"[
      {"blocker_task_id":"a","blocked_task_id":"b","state":"normal","note":"待ち"},
      {"blocker_task_id":"a","blocked_task_id":"c","state":"delayed"},
      {"blocker_task_id":"z","blocked_task_id":"d"}
    ]"#;
    let outside = |l: DisplayList| {
        let mut l = l;
        l.layers.retain(|layer| {
            !matches!(
                layer.kind,
                LayerKind::DependencyLinks | LayerKind::Dependencies
            )
        });
        serde_json::to_string(&l).unwrap()
    };
    let plain = outside(list(mixed, ChartOptions::default()));
    for id in ["a", "c", "e"] {
        let options = ChartOptions {
            highlight_task_id: Some(id.to_string()),
            ..Default::default()
        };
        assert_eq!(outside(list(mixed, options)), plain, "{id}");
    }
}

#[test]
fn both_entry_points_draw_the_faint_edges() {
    let options = s(r#"{"highlight_task_id":"c"}"#);
    let svg = render_svg(TASKS, FAN, options.clone(), s(ROWS));
    assert_eq!(svg.matches(r#"stroke-opacity="0.25""#).count(), 1, "{svg}");
    assert_eq!(svg.matches(r#"stroke-width="2.5""#).count(), 1);
    let canvas: serde_json::Value =
        serde_json::from_str(&render_canvas_commands(TASKS, FAN, options, s(ROWS))).unwrap();
    let faint: Vec<&serde_json::Value> = canvas["ops"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|op| op.get("StrokePathAlpha"))
        .collect();
    assert_eq!(faint.len(), 1);
    assert_eq!(faint[0]["alpha"], 0.25);
    assert_eq!(faint[0]["dash"], serde_json::Value::Null);
}

#[test]
fn a_faint_delayed_edge_keeps_its_dash() {
    let delayed = r#"[{"blocker_task_id":"a","blocked_task_id":"b","state":"delayed"},
                      {"blocker_task_id":"z","blocked_task_id":"d","state":"normal"}]"#;
    let options = s(r#"{"highlight_task_id":"d"}"#);
    let svg = render_svg(TASKS, delayed, options.clone(), s(ROWS));
    assert!(
        svg.contains(r#"stroke-dasharray="4,3" stroke-opacity="0.25""#),
        "{svg}"
    );
    let canvas: serde_json::Value =
        serde_json::from_str(&render_canvas_commands(TASKS, delayed, options, s(ROWS))).unwrap();
    let faint = canvas["ops"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|op| op.get("StrokePathAlpha"))
        .unwrap();
    assert_eq!(faint["dash"], "4,3");
}

#[test]
fn a_highlight_the_options_cannot_take_is_refused() {
    for (options, mentions) in [
        (
            r#"{"highlight_task_id":12}"#.to_string(),
            "expected a string",
        ),
        (
            format!(r#"{{"highlight_task_id":"{}"}}"#, "x".repeat(201)),
            "more than 200",
        ),
    ] {
        let v: serde_json::Value = serde_json::from_str(
            &render_svg_error(TASKS, FAN, s(&options), s(ROWS)).expect("refused"),
        )
        .unwrap();
        assert_eq!(v["code"], CODE_PARSE_ERROR);
        assert!(v["error"].as_str().unwrap().contains(mentions), "{v}");
    }
    let ok = format!(r#"{{"highlight_task_id":"{}"}}"#, "x".repeat(200));
    assert_eq!(render_svg_error(TASKS, FAN, s(&ok), s(ROWS)), None);
    let null = r#"{"highlight_task_id":null}"#;
    assert_eq!(
        render_svg(TASKS, FAN, s(null), s(ROWS)),
        render_svg(TASKS, FAN, None, s(ROWS))
    );
}

#[test]
fn every_point_stays_inside_the_chart_with_bundles_and_highlights() {
    for id in [None, Some("a"), Some("d")] {
        let options = ChartOptions {
            highlight_task_id: id.map(str::to_string),
            ..Default::default()
        };
        let l = list(FAN, options);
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
