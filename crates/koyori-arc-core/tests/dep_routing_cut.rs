//! 棒の無い終点へ入る辺を線と矢じりに切る規則が、図の端から入る辺にも効くこと。
//! 切った線と矢じりが継ぎ目で同じ所を二度塗らぬこと。
//! 設計書 docs/design/dep-routing.md の 3.4 にあたる。

use chrono::NaiveDate;
use koyori_arc_core::{
    build_display_list_with_rows, BackendOutput, CanvasBackend, ChartOptions, DisplayList, DrawOp,
    GanttDep, GanttGraph, GanttRow, GanttTask, LayerKind, PathSemantic, Primitive, RenderBackend,
    SvgBackend, ViewRange,
};

fn list(tasks: &str, deps: &str, rows: Option<&str>, options: ChartOptions) -> DisplayList {
    let tasks: Vec<GanttTask> = serde_json::from_str(tasks).unwrap();
    let deps: Vec<GanttDep> = serde_json::from_str(deps).unwrap();
    let rows: Option<Vec<GanttRow>> = rows.map(|r| serde_json::from_str(r).unwrap());
    let epoch = tasks.iter().map(|t| t.start).min().unwrap();
    let graph = GanttGraph { tasks, deps };
    build_display_list_with_rows(&graph, rows.as_deref(), epoch, &options)
}

/// Every edge path in drawing order: its layer, whether it has flat ends
/// (`FlatPath`), its semantic and its `d`.
fn edges(list: &DisplayList) -> Vec<(LayerKind, bool, PathSemantic, String)> {
    list.layers
        .iter()
        .filter(|l| matches!(l.kind, LayerKind::DependencyLinks | LayerKind::Dependencies))
        .flat_map(|l| {
            l.primitives.iter().filter_map(move |p| match p {
                Primitive::Path(p) => Some((l.kind, false, p.semantic, p.d.clone())),
                Primitive::FlatPath(p) => Some((l.kind, true, p.semantic, p.d.clone())),
                _ => None,
            })
        })
        .collect()
}

fn svg_of(list: &DisplayList) -> String {
    match SvgBackend.render(list) {
        BackendOutput::Svg(s) => s,
        _ => unreachable!(),
    }
}

/// The `<path>` element the SVG draws `d` with.
fn svg_path<'a>(svg: &'a str, d: &str) -> &'a str {
    let start = svg
        .find(&format!(r#"<path d="{d}""#))
        .unwrap_or_else(|| panic!("no path {d} in {svg}"));
    let end = start + svg[start..].find("/>").unwrap();
    &svg[start..end]
}

/// The canvas op drawing `d`.
fn canvas_op(list: &DisplayList, d: &str) -> DrawOp {
    let BackendOutput::CanvasCommands(buffer) = CanvasBackend.render(list) else {
        unreachable!()
    };
    buffer
        .ops
        .into_iter()
        .find(|op| match op {
            DrawOp::StrokePath { d: o, .. }
            | DrawOp::StrokePathAlpha { d: o, .. }
            | DrawOp::StrokeDashedPath { d: o, .. } => o == d,
            _ => false,
        })
        .unwrap_or_else(|| panic!("no canvas op for {d}"))
}

/// The last point of a path's `d`.
fn last_point(d: &str) -> (f64, f64) {
    let toks: Vec<&str> = d.split_whitespace().collect();
    let n = toks.len();
    (toks[n - 2].parse().unwrap(), toks[n - 1].parse().unwrap())
}

/// The first point of a path's `d`.
fn first_point(d: &str) -> (f64, f64) {
    let toks: Vec<&str> = d.split_whitespace().collect();
    assert_eq!(toks[0], "M", "{d}");
    (toks[1].parse().unwrap(), toks[2].parse().unwrap())
}

const A_AND_MILESTONE: &str = r#"[
  {"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"},
  {"id":"m","title":"M","progress_pct":0,"start":"2026-06-12","end":"2026-06-12"}
]"#;

/// The line (under the bars) and the head (over them) of the one edge drawn.
fn line_and_head(list: &DisplayList) -> (String, String) {
    let edges = edges(list);
    assert_eq!(edges.len(), 2, "a line and a head: {edges:?}");
    let (line, head) = (&edges[0], &edges[1]);
    assert_eq!(line.0, LayerKind::DependencyLinks, "{edges:?}");
    assert_eq!(head.0, LayerKind::Dependencies, "{edges:?}");
    assert!(line.1 && head.1, "both drawn with flat ends: {edges:?}");
    assert_eq!(line.2, head.2, "{edges:?}");
    (line.3.clone(), head.3.clone())
}

// 一、図の左端から入る辺（blocker_at の edge が start）も、マイルストーンへの矢じりを棒の上に描く（c09ff2c2・fe6ba389）

#[test]
fn an_edge_in_from_the_left_edge_draws_its_head_over_the_milestone() {
    let deps = r#"[{"blocker_task_id":"x","blocked_task_id":"m","state":"normal","blocker_at":{"edge":"start"}}]"#;
    let (line, head) = line_and_head(&list(A_AND_MILESTONE, deps, None, ChartOptions::default()));
    // The diamond is centred on x 450 (440 to 460 at the default bar); the
    // tip stops 2 short of it, and the line an arrow head before the tip.
    assert_eq!(line, "M 120 90 L 444 90");
    assert_eq!(head, "M 444 90 L 448 90 M 444 86 L 448 90 L 444 94");
    // A tall bar draws a wider diamond; the head stays over it.
    let tall = ChartOptions {
        bar_height: Some(80.0),
        ..ChartOptions::default()
    };
    let (line, head) = line_and_head(&list(A_AND_MILESTONE, deps, None, tall));
    assert_eq!(last_point(&line), first_point(&head), "{line} | {head}");
    assert!(head.contains(" L 448 "), "{head}");
}

// 二、図の右端から入る辺は矢じりが左を向く。切る所も左向きに取る

#[test]
fn an_edge_in_from_the_right_edge_is_cut_with_its_head_pointing_left() {
    // A task past the milestone keeps the chart's right edge clear of it.
    let tasks = r#"[
      {"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"},
      {"id":"m","title":"M","progress_pct":0,"start":"2026-06-12","end":"2026-06-12"},
      {"id":"z","title":"Z","progress_pct":0,"start":"2026-06-18","end":"2026-06-20"}
    ]"#;
    let deps = r#"[{"blocker_task_id":"x","blocked_task_id":"m","state":"normal","blocker_at":{"edge":"end"}}]"#;
    let (line, head) = line_and_head(&list(tasks, deps, None, ChartOptions::default()));
    // The run goes left into the tip at 448: the head opens back to the right.
    assert_eq!(head, "M 452 90 L 448 90 M 452 86 L 448 90 L 452 94");
    let (start, _) = first_point(&line);
    assert!(start > 452.0, "the line comes in from the right: {line}");
    assert_eq!(last_point(&line), (452.0, 90.0), "{line}");
}

// 三、行の点の日が表示の範囲の外にある辺（図の端に立つ）も同じ規則で切る

#[test]
fn an_edge_from_a_day_outside_the_view_is_cut_as_an_edge_in_from_that_side() {
    let rows = r#"[{"kind":"group"},{"kind":"task","task_id":"a"},{"kind":"task","task_id":"m"}]"#;
    let view = |options: ChartOptions| ChartOptions {
        view: Some(ViewRange {
            from: NaiveDate::from_ymd_opt(2026, 6, 1).unwrap(),
            to: NaiveDate::from_ymd_opt(2026, 6, 20).unwrap(),
        }),
        ..options
    };
    for (day, from_right) in [("2026-05-20", false), ("2026-06-25", true)] {
        let deps = format!(
            r#"[{{"blocker_task_id":"x","blocked_task_id":"m","state":"normal","blocker_at":{{"row":0,"day":"{day}"}}}}]"#
        );
        let list = list(
            A_AND_MILESTONE,
            &deps,
            Some(rows),
            view(ChartOptions::default()),
        );
        let (line, head) = line_and_head(&list);
        let (cut, y) = last_point(&line);
        assert_eq!(first_point(&head), (cut, y), "{day}: {line} | {head}");
        // The tip is an arrow head past the cut, the way the run goes.
        let toks: Vec<&str> = head.split_whitespace().collect();
        let tip: f64 = toks[4].parse().unwrap();
        let back: f64 = toks[7].parse().unwrap();
        if from_right {
            assert_eq!((cut - tip, back - tip), (4.0, 4.0), "{day}: {head}");
        } else {
            assert_eq!((tip - cut, tip - back), (4.0, 4.0), "{day}: {head}");
        }
    }
}

// 四、切った線と矢じりは、継ぎ目で同じ所を二度塗らない（b2c247a8）

#[test]
fn a_faint_edge_s_line_and_head_meet_with_flat_ends() {
    // A 20px bar: the diamond (half 10) does not reach the seam of a plain
    // edge, whose tip stops 13 short of the milestone. The highlighted styled
    // edge b to c is opaque, so the faint plain edge a to m moves under the
    // bars and is cut there.
    let tasks = r#"[
      {"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"},
      {"id":"b","title":"B","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"},
      {"id":"c","title":"C","progress_pct":0,"start":"2026-06-08","end":"2026-06-10"},
      {"id":"m","title":"M","progress_pct":0,"start":"2026-06-12","end":"2026-06-12"}
    ]"#;
    let deps = r#"[
      {"blocker_task_id":"a","blocked_task_id":"m"},
      {"blocker_task_id":"b","blocked_task_id":"c","state":"normal"}
    ]"#;
    let options = ChartOptions {
        bar_height: Some(20.0),
        highlight_task_id: Some("b".to_string()),
        ..ChartOptions::default()
    };
    let list = list(tasks, deps, None, options);
    let faint: Vec<_> = edges(&list)
        .into_iter()
        .filter(|e| e.2 == PathSemantic::DimmedDependencyArrow)
        .collect();
    assert_eq!(faint.len(), 2, "the faint edge's line and head: {faint:?}");
    let (line, head) = (&faint[0], &faint[1]);
    assert_eq!(
        (line.0, head.0),
        (LayerKind::DependencyLinks, LayerKind::Dependencies)
    );
    assert!(line.1 && head.1, "{faint:?}");
    // End to end: the line stops where the head starts.
    assert_eq!(last_point(&line.3), first_point(&head.3), "{faint:?}");

    // SVG: both drawn with flat ends, at the faint opacity; nothing else is.
    let svg = svg_of(&list);
    for d in [&line.3, &head.3] {
        let el = svg_path(&svg, d);
        assert!(el.contains(r#"stroke-linecap="butt""#), "{el}");
        assert!(el.contains(r#"stroke-opacity="0.25""#), "{el}");
    }
    assert_eq!(svg.matches(r#"stroke-linecap="butt""#).count(), 2, "{svg}");

    // Canvas strokes every path with flat ends: the same two paths, at the
    // same opacity, meet end to end there too.
    for d in [&line.3, &head.3] {
        match canvas_op(&list, d) {
            DrawOp::StrokePathAlpha { alpha, .. } => assert_eq!(alpha, 0.25),
            op => panic!("{op:?}"),
        }
    }
}

#[test]
fn a_styled_edge_s_line_and_head_meet_with_flat_ends() {
    let deps = r#"[{"blocker_task_id":"a","blocked_task_id":"m","state":"normal"}]"#;
    let list = list(A_AND_MILESTONE, deps, None, ChartOptions::default());
    let (line, head) = line_and_head(&list);
    assert_eq!(last_point(&line), first_point(&head), "{line} | {head}");
    let svg = svg_of(&list);
    for d in [&line, &head] {
        assert!(
            svg_path(&svg, d).contains(r#"stroke-linecap="butt""#),
            "{svg}"
        );
    }
}

#[test]
fn an_edge_into_a_bar_keeps_its_round_ends() {
    let tasks = r#"[
      {"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"},
      {"id":"c","title":"C","progress_pct":0,"start":"2026-06-08","end":"2026-06-10"}
    ]"#;
    for deps in [
        r#"[{"blocker_task_id":"a","blocked_task_id":"c","state":"normal"}]"#,
        r#"[{"blocker_task_id":"a","blocked_task_id":"c"}]"#,
        r#"[{"blocker_task_id":"x","blocked_task_id":"c","state":"normal","blocker_at":{"edge":"start"}}]"#,
    ] {
        let list = list(tasks, deps, None, ChartOptions::default());
        let edges = edges(&list);
        assert_eq!(edges.len(), 1, "{edges:?}");
        assert!(!edges[0].1, "{edges:?}");
        let svg = svg_of(&list);
        assert!(!svg.contains(r#"stroke-linecap="butt""#), "{svg}");
    }
}
