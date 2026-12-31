//! 棒の無い終点（マイルストーンと point の行）へ入る辺の矢じりを、鍵の有無を問わず棒の上の層に描くこと。
//! 設計書 docs/design/dep-routing.md の 3.4 にあたる。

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

/// The edge paths in drawing order: their layer, semantic and `d`.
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

/// How many arrow heads a path draws: a head is `M hx hy L tx ty L hx hy2`
/// or the relative `m -4 -4 l 4 4 l -4 4`.
fn arrows(d: &str) -> usize {
    let toks: Vec<&str> = d.split_whitespace().collect();
    let relative = d.matches(" m -").count();
    let absolute = toks
        .windows(9)
        .filter(|w| w[0] == "M" && w[3] == "L" && w[6] == "L" && w[1] == w[7])
        .count();
    relative + absolute
}

/// The subpaths of a head path: each `M cut y L tip y` with the arrow after it.
/// Returns `(cut, tip)` for each.
fn head_runs(d: &str) -> Vec<(f64, f64)> {
    let toks: Vec<&str> = d.split_whitespace().collect();
    let mut runs = Vec::new();
    let mut i = 0;
    while i + 5 < toks.len() {
        if toks[i] == "M" && toks[i + 3] == "L" && toks[i + 2] == toks[i + 5] {
            let cut: f64 = toks[i + 1].parse().unwrap();
            let tip: f64 = toks[i + 4].parse().unwrap();
            if tip > cut || (tip - cut).abs() < 1e-9 {
                runs.push((cut, tip));
                // skip the arrow that follows
                i += 6 + 9;
                continue;
            }
        }
        i += 1;
    }
    runs
}

fn tall() -> ChartOptions {
    ChartOptions {
        row_height: Some(100.0),
        bar_height: Some(80.0),
        ..Default::default()
    }
}

// (1) 同じマイルストーンへ、鍵のある濃い辺（done と delayed）と淡い辺が入る

#[test]
fn opaque_styled_heads_into_a_milestone_go_over_the_faint_head_and_the_diamond() {
    let tasks = r#"[
      {"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"},
      {"id":"b","title":"B","progress_pct":0,"start":"2026-06-01","end":"2026-06-05"},
      {"id":"c","title":"C","progress_pct":0,"start":"2026-06-01","end":"2026-06-06"},
      {"id":"m","title":"M","progress_pct":0,"start":"2026-06-12","end":"2026-06-12"}
    ]"#;
    let deps = r#"[
      {"blocker_task_id":"a","blocked_task_id":"m"},
      {"blocker_task_id":"b","blocked_task_id":"m","state":"done"},
      {"blocker_task_id":"c","blocked_task_id":"m","state":"delayed"}
    ]"#;
    let l = list(
        tasks,
        deps,
        None,
        ChartOptions {
            dep_emphasis: DepEmphasis::Tiered,
            ..tall()
        },
    );
    let layers = edge_layers(&l);
    let upper: Vec<_> = layers
        .iter()
        .filter(|(kind, _, _)| *kind == LayerKind::Dependencies)
        .collect();
    let at = |sem: PathSemantic| {
        upper
            .iter()
            .position(|(_, s, d)| *s == sem && arrows(d) > 0)
            .unwrap_or_else(|| panic!("{sem:?} head over the bars: {layers:?}"))
    };
    let faint = at(PathSemantic::MutedDependencyArrow);
    let done = at(PathSemantic::DependencyArrow);
    let delayed = at(PathSemantic::DelayedDependencyArrow);
    assert!(
        faint < done && faint < delayed,
        "the faint head first: {layers:?}"
    );
    // The styled lines stay under the bars, without their heads.
    for sem in [
        PathSemantic::DependencyArrow,
        PathSemantic::DelayedDependencyArrow,
    ] {
        let line = layers
            .iter()
            .find(|(kind, s, _)| *kind == LayerKind::DependencyLinks && *s == sem)
            .unwrap_or_else(|| panic!("{layers:?}"));
        assert_eq!(arrows(&line.2), 0, "{}", line.2);
    }
    // The dependency layers come after the bars except the styled lines'.
    let bars = l
        .layers
        .iter()
        .position(|x| x.kind == LayerKind::Bars)
        .unwrap();
    let upper_at = l
        .layers
        .iter()
        .position(|x| x.kind == LayerKind::Dependencies)
        .unwrap();
    assert!(upper_at > bars);
}

// (2) point の行へ入る鍵のある辺の矢じりは、点に隠れぬ

#[test]
fn a_styled_head_into_a_point_row_goes_over_the_dot() {
    let tasks = r#"[
      {"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"},
      {"id":"m","title":"M","progress_pct":0,"start":"2026-06-25","end":"2026-06-26"}
    ]"#;
    let rows = r#"[{"kind":"task","task_id":"a"},{"kind":"task","task_id":"m","shape":"point"}]"#;
    let deps = r#"[{"blocker_task_id":"a","blocked_task_id":"m","state":"normal"}]"#;
    let l = list(
        tasks,
        deps,
        Some(rows),
        ChartOptions {
            px_per_day: Some(4.0),
            ..tall()
        },
    );
    let layers = edge_layers(&l);
    let head = layers
        .iter()
        .find(|(kind, _, _)| *kind == LayerKind::Dependencies)
        .unwrap_or_else(|| panic!("the head over the dot: {layers:?}"));
    assert_eq!(head.1, PathSemantic::DependencyArrow);
    assert_eq!(arrows(&head.2), 1, "{}", head.2);
    let line = layers
        .iter()
        .find(|(kind, _, _)| *kind == LayerKind::DependencyLinks)
        .unwrap_or_else(|| panic!("{layers:?}"));
    assert_eq!(arrows(&line.2), 0, "{}", line.2);
}

// (3) 回り込みの辺の矢じりの切り出し（left から走る区間の終わり）

#[test]
fn a_detour_into_a_milestone_is_cut_at_the_end_of_its_last_run() {
    // The milestone is on a day before the blocker ends: the edge turns back
    // round the milestone's row and runs right into it from 12px left.
    let tasks = r#"[
      {"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-20"},
      {"id":"m","title":"M","progress_pct":0,"start":"2026-06-10","end":"2026-06-10"}
    ]"#;
    let deps = r#"[{"blocker_task_id":"a","blocked_task_id":"m","state":"normal"}]"#;
    let l = list(tasks, deps, None, tall());
    let layers = edge_layers(&l);
    let head = layers
        .iter()
        .find(|(kind, _, _)| *kind == LayerKind::Dependencies)
        .unwrap_or_else(|| panic!("{layers:?}"));
    let runs = head_runs(&head.2);
    assert_eq!(runs.len(), 1, "{}", head.2);
    let (cut, tip) = runs[0];
    // A run of 12px: the head takes the arrow's length off its end.
    assert_eq!(tip - cut, 4.0, "{}", head.2);
    // The line turns back round the row and stops where the head starts.
    let line = &layers
        .iter()
        .find(|(kind, _, _)| *kind == LayerKind::DependencyLinks)
        .unwrap()
        .2;
    assert!(
        line.matches(" Q ").count() >= 3,
        "a route round the row: {line}"
    );
    assert!(line.contains(&format!(" L {cut} ")), "{line}");
}

// (5) 鍵のある辺が全て窓の外でも、淡い辺の層は窓の無い図と同じ

#[test]
fn a_faint_edge_into_a_milestone_keeps_its_layers_with_every_styled_edge_out_of_the_window() {
    // Rows 0-1: a plain edge into the milestone m. Rows 18-20: a highlighted
    // styled edge, far below the window at the top.
    let mut tasks = vec![
        r#"{"id":"a","title":"A","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"}"#
            .to_string(),
        r#"{"id":"m","title":"M","progress_pct":0,"start":"2026-06-10","end":"2026-06-10"}"#
            .to_string(),
    ];
    for n in 2..=17 {
        tasks.push(format!(
            r#"{{"id":"f{n}","title":"F{n}","progress_pct":0,"start":"2026-06-01","end":"2026-06-03"}}"#
        ));
    }
    tasks.push(
        r#"{"id":"x","title":"X","progress_pct":0,"start":"2026-06-01","end":"2026-06-04"}"#
            .to_string(),
    );
    tasks.push(
        r#"{"id":"y","title":"Y","progress_pct":0,"start":"2026-06-08","end":"2026-06-12"}"#
            .to_string(),
    );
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
      {"blocker_task_id":"a","blocked_task_id":"m"},
      {"blocker_task_id":"x","blocked_task_id":"y","state":"normal"}
    ]"#;
    let faint = |viewport: Option<ScrollViewport>| {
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
            .filter(|(_, sem, _)| *sem == PathSemantic::DimmedDependencyArrow)
            .map(|(kind, _, d)| (kind, arrows(&d)))
            .collect::<Vec<_>>()
    };
    let whole = faint(None);
    assert_eq!(
        whole,
        vec![
            (LayerKind::DependencyLinks, 0),
            (LayerKind::Dependencies, 1)
        ],
        "the line under, the head over"
    );
    // At the top no styled edge touches the window; the layers stay.
    let top = faint(Some(ScrollViewport {
        scroll_y: 0.0,
        client_height: 200.0,
    }));
    assert_eq!(top, whole);
}

// (6) 束ねた鍵のある辺では、矢じりの切り出しが枝の終わりだけに当たり、幹は棒の下のまま

#[test]
fn a_bundle_cuts_only_the_heads_of_its_branches_into_milestones() {
    // `p` blocks two milestones and a bar, all straight in, on one trunk.
    let tasks = r#"[
      {"id":"p","title":"P","progress_pct":0,"start":"2026-06-01","end":"2026-06-05"},
      {"id":"m1","title":"M1","progress_pct":0,"start":"2026-06-10","end":"2026-06-10"},
      {"id":"q","title":"Q","progress_pct":0,"start":"2026-06-11","end":"2026-06-14"},
      {"id":"m2","title":"M2","progress_pct":0,"start":"2026-06-12","end":"2026-06-12"}
    ]"#;
    let rows = r#"[{"kind":"task","task_id":"p"},{"kind":"task","task_id":"m1"},
      {"kind":"task","task_id":"q"},{"kind":"task","task_id":"m2"}]"#;
    let deps = r#"[
      {"blocker_task_id":"p","blocked_task_id":"m1","state":"normal"},
      {"blocker_task_id":"p","blocked_task_id":"q","state":"normal"},
      {"blocker_task_id":"p","blocked_task_id":"m2","state":"normal"}
    ]"#;
    let l = list(tasks, deps, Some(rows), tall());
    let layers = edge_layers(&l);
    let lines: Vec<_> = layers
        .iter()
        .filter(|(kind, _, _)| *kind == LayerKind::DependencyLinks)
        .collect();
    assert_eq!(lines.len(), 1, "one trunk: {layers:?}");
    // The trunk and the branch into the bar keep their head under the bars.
    assert_eq!(arrows(&lines[0].2), 1, "{}", lines[0].2);
    let heads: Vec<_> = layers
        .iter()
        .filter(|(kind, _, _)| *kind == LayerKind::Dependencies)
        .collect();
    assert_eq!(heads.len(), 1, "{layers:?}");
    let runs = head_runs(&heads[0].2);
    assert_eq!(runs.len(), 2, "two heads: {}", heads[0].2);
    // Only the branches' last short runs go over the bars, not the trunk.
    let trunk_x: f64 = lines[0]
        .2
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    for (cut, tip) in runs {
        assert!(tip - cut <= 4.0 + 1e-9 && cut > trunk_x, "{}", heads[0].2);
        assert!(
            lines[0].2.contains(&format!(" L {cut} ")),
            "the line stops at {cut}: {}",
            lines[0].2
        );
    }
}
