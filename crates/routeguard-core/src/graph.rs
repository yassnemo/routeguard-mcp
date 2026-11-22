use crate::models::{
    GraphEdge, GraphNode, NavigationGraph, NavigationLink, Resolution, Route, SourceLocation,
};
use petgraph::{Direction, Graph, algo::connected_components, graph::NodeIndex, visit::Dfs};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn build(routes: &[Route], links: &[NavigationLink], root_key: &str) -> NavigationGraph {
    let mut graph = Graph::<&str, ()>::new();
    let nodes: BTreeMap<_, _> = routes
        .iter()
        .map(|route| (route.id.as_str(), graph.add_node(&route.id)))
        .collect();
    let roots: Vec<_> = routes
        .iter()
        .filter(|route| {
            route.pattern.is_none()
                && route.path.trim_end_matches('/') == root_key.trim_end_matches('/')
        })
        .filter_map(|route| nodes.get(route.id.as_str()).copied())
        .collect();
    let mut edges: BTreeMap<(&str, &str), BTreeSet<SourceLocation>> = BTreeMap::new();
    for link in links {
        if let (Some(from), Some(to)) = (&link.owning_route, &link.target_route) {
            edges
                .entry((from, to))
                .or_default()
                .insert(link.source.clone());
        }
    }
    let edges = edges
        .into_iter()
        .filter_map(|((from, to), sources)| {
            graph.add_edge(*nodes.get(from)?, *nodes.get(to)?, ());
            Some(GraphEdge {
                from: from.into(),
                to: to.into(),
                sources: sources.into_iter().collect(),
            })
        })
        .collect();
    let mut reachable = BTreeSet::<NodeIndex>::new();
    let mut dfs = Dfs::empty(&graph);
    for &root in &roots {
        dfs.move_to(root);
        while let Some(node) = dfs.next(&graph) {
            reachable.insert(node);
        }
    }
    let graph_nodes = nodes
        .into_iter()
        .map(|(id, index)| GraphNode {
            route_id: id.into(),
            incoming: graph.neighbors_directed(index, Direction::Incoming).count(),
            incoming_from_other_routes: graph
                .neighbors_directed(index, Direction::Incoming)
                .filter(|&node| node != index)
                .count(),
            outgoing: graph.neighbors_directed(index, Direction::Outgoing).count(),
            reachable_from_root: reachable.contains(&index),
        })
        .collect();
    NavigationGraph {
        nodes: graph_nodes,
        edges,
        root_routes: roots.len(),
        reachable_routes: reachable.len(),
        weak_components: connected_components(&graph),
        unresolved_links: links
            .iter()
            .filter(|link| link.resolution == Resolution::Unresolved)
            .count(),
        unowned_links: links
            .iter()
            .filter(|link| link.owning_route.is_none() && link.resolution != Resolution::Ignored)
            .count(),
    }
}
