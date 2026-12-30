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
                Primitive::Path(p) => Some((l.kind, p.semantic, p.d.clone())),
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
    // milestone, so it stays over the bars all the same.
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
    assert_eq!(faint.len(), 1, "{layers:?}");
    assert_eq!(faint[0].0, LayerKind::Dependencies, "{layers:?}");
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
