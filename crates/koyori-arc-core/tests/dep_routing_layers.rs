//! 薄い鍵の無い辺の層（棒の上か下か）が、設計書 docs/design/dep-routing.md の 3.4 のとおりに決まること。

use koyori_arc_core::{
    build_display_list_with_rows, ChartOptions, DepEmphasis, DisplayList, GanttDep, GanttGraph,
    GanttRow, GanttTask, LayerKind, PathSemantic, Primitive, ScrollViewport,
};

fn list(tasks: &str, deps: &str, rows: Option<&str>, options: ChartOptions) -> DisplayList {
    let tasks: Vec<GanttTask> = serde_json::from_str(tasks).unwrap();
    let deps: Vec<GanttDep> = serde_json::from_str(deps).unwrap();
    let rows: Option<Vec<GanttRow>> = rows.map(|r| serde_json::from_str(r).unwrap());
    let epoch = tasks.iter().map(|t| t.start).min().unwrap();
    let graph = GanttGraph { tasks, deps };
    build_display_list_with_rows(&graph, rows.as_deref(), epoch, &options)
}

/// The layer each edge path is in, with its semantic, in drawing order.
fn edge_layers(list: &DisplayList) -> Vec<(LayerKind, PathSemantic, String)> {
    list.layers
        .iter()
        .filter(|l| matches!(l.kind, LayerKind::DependencyLinks | LayerKind::Dependencies))
        .flat_map(|l| {
            l.primitives.iter().filter_map(move |p| match p {
                Primitive::Path(p) | Primitive::FlatPath(p) => {
                    Some((l.kind, p.semantic, p.d.clone()))
                }
                _ => None,
            })
        })
        .collect()
}

// 一、マイルストーンへの淡い辺の矢じりは、菱形に隠れない（4adef6f1）

/// `a` blocks the milestone `m` with a plain edge (no state); `c` blocks `d`
/// with a styled edge.
const MILESTONE_TASKS: &str = r#"[
  {"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"},
  {"id":"m","title":"M","progress_pct":0,"start":"2026-06-10","end":"2026-06-10"},
  {"id":"c","title":"C","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"},
  {"id":"d","title":"D","progress_pct":0,"start":"2026-06-08","end":"2026-06-12"}
]"#;
const MILESTONE_DEPS: &str = r#"[
  {"blocker_task_id":"a","blocked_task_id":"m"},
  {"blocker_task_id":"c","blocked_task_id":"d","state":"normal"}
]"#;

fn tall(emphasis: DepEmphasis, highlight: Option<&str>) -> ChartOptions {
    ChartOptions {
        dep_emphasis: emphasis,
        highlight_task_id: highlight.map(str::to_string),
        row_height: Some(100.0),
        bar_height: Some(80.0),
        ..Default::default()
    }
}

#[test]
fn faint_edges_with_no_opaque_edge_to_go_under_stay_over_the_bars() {
    // Tiered without a highlight: both edges are faint. With nothing opaque
    // to keep above, the plain edge stays over the bars, where the arrow head
    // into the milestone's diamond shows.
    let l = list(
        MILESTONE_TASKS,
        MILESTONE_DEPS,
        None,
        tall(DepEmphasis::Tiered, None),
    );
    let plain: Vec<_> = edge_layers(&l)
        .into_iter()
        .filter(|(kind, _, _)| *kind == LayerKind::Dependencies)
        .collect();
    assert_eq!(plain.len(), 1, "{:?}", edge_layers(&l));
    assert_eq!(plain[0].1, PathSemantic::MutedDependencyArrow);
}

#[test]
fn a_faint_edge_into_a_milestone_stays_over_the_bars_under_a_highlight() {
    // `c`-`d` is highlighted (opaque); `a`-`m` is faint and ends at the
    // milestone. Its line goes under the bars with the other faint edges; its
    // head stays over the bars, where the diamond does not hide it.
    let l = list(
        MILESTONE_TASKS,
        MILESTONE_DEPS,
        None,
        tall(DepEmphasis::Flat, Some("c")),
    );
    let layers = edge_layers(&l);
    let faint: Vec<_> = layers
        .iter()
        .filter(|(_, sem, _)| *sem == PathSemantic::DimmedDependencyArrow)
        .collect();
    assert_eq!(faint.len(), 2, "the line and the head: {layers:?}");
    assert_eq!(faint[0].0, LayerKind::DependencyLinks, "{layers:?}");
    assert_eq!(faint[1].0, LayerKind::Dependencies, "{layers:?}");
    assert!(
        faint[1].2.contains(" m -"),
        "the head carries the arrow: {layers:?}"
    );
    assert!(
        !faint[0].2.contains(" m -"),
        "the line does not: {layers:?}"
    );
}

// 二、スクロールだけで、薄い辺の層が変わらぬ（8f086ddd）

#[test]
fn a_faint_plain_edge_keeps_its_layer_however_the_chart_scrolls() {
    // `a` (row 0) to `b` (row 2) with no state, over `m`'s bar on row 1; a
    // delayed edge from row 11 to row 13, whose blocker is highlighted.
    let mut tasks = vec![
        r#"{"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-03"}"#
            .to_string(),
        r#"{"id":"m","title":"M","progress_pct":0,"start":"2026-06-01","end":"2026-06-20"}"#
            .to_string(),
        r#"{"id":"b","title":"B","progress_pct":0,"start":"2026-06-05","end":"2026-06-08"}"#
            .to_string(),
    ];
    for n in 3..=13 {
        let id = match n {
            11 => "x".to_string(),
            13 => "y".to_string(),
            _ => format!("f{n}"),
        };
        let start = if n == 13 { "2026-06-12" } else { "2026-06-01" };
        tasks.push(format!(
            r#"{{"id":"{id}","title":"{id}","progress_pct":0,"start":"{start}","end":"2026-06-15"}}"#
        ));
    }
    let tasks = format!("[{}]", tasks.join(","));
    let ids: Vec<String> = serde_json::from_str::<Vec<serde_json::Value>>(&tasks)
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_string())
        .collect();
    let rows = format!(
        "[{}]",
        ids.iter()
            .map(|id| format!(r#"{{"kind":"task","task_id":"{id}"}}"#))
            .collect::<Vec<_>>()
            .join(",")
    );
    let deps = r#"[
      {"blocker_task_id":"a","blocked_task_id":"b"},
      {"blocker_task_id":"x","blocked_task_id":"y","state":"delayed"}
    ]"#;
    let faint_layer = |viewport: Option<ScrollViewport>| {
        let l = list(
            &tasks,
            deps,
            Some(&rows),
            ChartOptions {
                highlight_task_id: Some("x".to_string()),
                scroll_viewport: viewport,
                ..Default::default()
            },
        );
        edge_layers(&l)
            .into_iter()
            .find(|(_, sem, _)| *sem == PathSemantic::DimmedDependencyArrow)
            .map(|(kind, _, _)| kind)
    };
    let whole = faint_layer(None).expect("the faint edge is drawn");
    for scroll_y in [0.0, 40.0, 80.0, 120.0, 160.0, 200.0] {
        let at = faint_layer(Some(ScrollViewport {
            scroll_y,
            client_height: 300.0,
        }));
        if let Some(kind) = at {
            assert_eq!(kind, whole, "scroll_y {scroll_y}");
        }
    }
    // The faint edge is drawn in the top windows, so the loop compared some.
    assert!(faint_layer(Some(ScrollViewport {
        scroll_y: 0.0,
        client_height: 300.0
    }))
    .is_some());
}

// 三、棒の無い終点（マイルストーンと point の行）へ入る淡い辺は、線を棒の下に、矢じりだけを棒の上に描く

/// The x values a path visits (every number in an x place: the first of each
/// pair after M, L and m).
fn xs_of(d: &str) -> Vec<f64> {
    let toks: Vec<&str> = d.split_whitespace().collect();
    let mut xs = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if matches!(toks[i], "M" | "L") {
            xs.push(toks[i + 1].parse().unwrap());
            i += 3;
        } else {
            i += 1;
        }
    }
    xs
}

#[test]
fn a_faint_edge_into_a_point_row_keeps_its_head_over_the_dot() {
    // 指摘の再現: 棒が高く（80）日幅が狭い（4）図で、点の行の m へ状態の無い辺を引き、
    // 別の課題 c の辺を強調する。
    let tasks = r#"[
      {"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"},
      {"id":"m","title":"M","progress_pct":0,"start":"2026-06-25","end":"2026-06-26"},
      {"id":"c","title":"C","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"},
      {"id":"d","title":"D","progress_pct":0,"start":"2026-06-08","end":"2026-06-12"}
    ]"#;
    let rows = r#"[{"kind":"task","task_id":"a"},{"kind":"task","task_id":"m","shape":"point"},
      {"kind":"task","task_id":"c"},{"kind":"task","task_id":"d"}]"#;
    let deps = r#"[
      {"blocker_task_id":"a","blocked_task_id":"m"},
      {"blocker_task_id":"c","blocked_task_id":"d","state":"normal"}
    ]"#;
    let l = list(
        tasks,
        deps,
        Some(rows),
        ChartOptions {
            highlight_task_id: Some("c".to_string()),
            row_height: Some(100.0),
            bar_height: Some(80.0),
            px_per_day: Some(4.0),
            ..Default::default()
        },
    );
    let layers = edge_layers(&l);
    let heads: Vec<_> = layers
        .iter()
        .filter(|(kind, sem, _)| {
            *kind == LayerKind::Dependencies && *sem == PathSemantic::DimmedDependencyArrow
        })
        .collect();
    assert_eq!(heads.len(), 1, "the head stays over the dot: {layers:?}");
    assert!(heads[0].2.contains(" m -"), "{layers:?}");
}

#[test]
fn a_faint_edge_into_a_milestone_runs_under_an_opaque_edge_but_for_its_head() {
    // 指摘の再現: A→M（状態なし、淡い）と B→C（done、不透明）の縦線が同じ x に重なる。
    // 淡い線は B→C の下に描き、棒の上に出すのはマイルストーンの手前の矢じりだけ。
    let tasks = r#"[
      {"id":"A","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-12"},
      {"id":"B","title":"B","progress_pct":0,"start":"2026-06-01","end":"2026-06-06"},
      {"id":"C","title":"C","progress_pct":0,"start":"2026-06-20","end":"2026-06-25"},
      {"id":"M","title":"M","progress_pct":0,"start":"2026-06-30","end":"2026-06-30"}
    ]"#;
    let rows = r#"[{"kind":"task","task_id":"A"},{"kind":"task","task_id":"B"},
      {"kind":"task","task_id":"C"},{"kind":"task","task_id":"M"}]"#;
    let deps = r#"[
      {"blocker_task_id":"A","blocked_task_id":"M"},
      {"blocker_task_id":"B","blocked_task_id":"C","state":"done"}
    ]"#;
    let l = list(
        tasks,
        deps,
        Some(rows),
        ChartOptions {
            dep_emphasis: DepEmphasis::Tiered,
            px_per_day: Some(4.0),
            ..Default::default()
        },
    );
    let layers = edge_layers(&l);
    let at = |pred: &dyn Fn(&(LayerKind, PathSemantic, String)) -> bool| {
        layers
            .iter()
            .position(pred)
            .unwrap_or_else(|| panic!("{layers:?}"))
    };
    let faint_line = at(&|(kind, sem, _)| {
        *kind == LayerKind::DependencyLinks && *sem == PathSemantic::MutedDependencyArrow
    });
    let done = at(&|(_, sem, _)| *sem == PathSemantic::DependencyArrow);
    assert!(
        faint_line < done,
        "the faint line comes before the opaque one: {layers:?}"
    );
    // The head over the bars covers only the last short run before the tip.
    let head = &layers[at(&|(kind, sem, _)| {
        *kind == LayerKind::Dependencies && *sem == PathSemantic::MutedDependencyArrow
    })]
    .2;
    let xs = xs_of(head);
    let (lo, hi) = xs
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    assert!(hi - lo <= 4.0 + 1e-9, "a short head, not the route: {head}");
    // The line stops where the head starts: nothing is drawn twice.
    let line = &layers[faint_line].2;
    let line_end = *xs_of(line).last().unwrap();
    assert_eq!(line_end, lo, "{line} | {head}");
}

#[test]
fn an_opaque_edge_into_a_milestone_is_drawn_over_a_faint_ones_head() {
    // 同じマイルストーンへ、強調した辺（不透明）と淡い辺が入る。淡い辺の矢じりを先に、
    // 不透明な辺を後に描く。強調した課題の鍵のある辺が別にあるので、淡い辺の線は棒の下へ移る。
    let tasks = r#"[
      {"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"},
      {"id":"x","title":"X","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"},
      {"id":"m","title":"M","progress_pct":0,"start":"2026-06-10","end":"2026-06-10"},
      {"id":"d","title":"D","progress_pct":0,"start":"2026-06-08","end":"2026-06-12"}
    ]"#;
    let deps = r#"[
      {"blocker_task_id":"a","blocked_task_id":"m"},
      {"blocker_task_id":"x","blocked_task_id":"m"},
      {"blocker_task_id":"a","blocked_task_id":"d","state":"normal"}
    ]"#;
    let l = list(tasks, deps, None, tall(DepEmphasis::Flat, Some("a")));
    let layers = edge_layers(&l);
    let upper: Vec<_> = layers
        .iter()
        .filter(|(kind, _, _)| *kind == LayerKind::Dependencies)
        .collect();
    let faint_head = upper
        .iter()
        .position(|(_, sem, _)| *sem == PathSemantic::DimmedDependencyArrow)
        .unwrap_or_else(|| panic!("{layers:?}"));
    let strong = upper
        .iter()
        .position(|(_, sem, _)| *sem == PathSemantic::DependencyArrow)
        .unwrap_or_else(|| panic!("{layers:?}"));
    assert!(
        faint_head < strong,
        "the opaque edge comes after: {layers:?}"
    );
}
