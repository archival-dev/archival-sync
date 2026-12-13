//! What each row of a history graph draws in its lane strip. The engine gives every node a row,
//! a lane and its parents' rows; this cuts the edges between them into one row's worth each.

use archival_sync::ui::Graph;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    /// Leaves the node's lane at the row's centre and runs off the bottom.
    Leaving,
    /// Comes in from the top and reaches the parent's lane at the row's centre.
    Arriving,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
    Line {
        lane: u32,
        from: End,
        to: End,
        color: u32,
    },
    /// Half of the bend an edge makes between two lanes, which spans this row and the next.
    Bend {
        from: u32,
        to: u32,
        half: Half,
        color: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dot {
    pub lane: u32,
    pub head: bool,
    pub tip: bool,
    pub detached: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub strokes: Vec<Stroke>,
    pub dot: Dot,
}

pub fn rows(graph: &Graph) -> Vec<Row> {
    let mut rows: Vec<Row> = graph
        .nodes
        .iter()
        .map(|node| Row {
            strokes: Vec::new(),
            dot: Dot {
                lane: node.lane,
                head: node.head,
                tip: node.tip,
                detached: node.detached,
            },
        })
        .collect();
    for (row, node) in graph.nodes.iter().enumerate() {
        for &parent in &node.parents {
            let parent = parent as usize;
            let Some(to) = graph.nodes.get(parent).map(|node| node.lane) else {
                continue;
            };
            if parent <= row {
                continue;
            }
            let color = if node.lane != 0 { node.lane } else { to };
            let line = |from, to_end| Stroke::Line {
                lane: to,
                from,
                to: to_end,
                color,
            };
            let mut through = row + 1;
            if node.lane == to {
                rows[row].strokes.push(line(End::Center, End::Bottom));
            } else {
                let bend = |half| Stroke::Bend {
                    from: node.lane,
                    to,
                    half,
                    color,
                };
                rows[row].strokes.push(bend(Half::Leaving));
                rows[row + 1].strokes.push(bend(Half::Arriving));
                if parent == row + 1 {
                    continue;
                }
                rows[row + 1].strokes.push(line(End::Center, End::Bottom));
                through = row + 2;
            }
            for between in &mut rows[through..parent] {
                between.strokes.push(line(End::Top, End::Bottom));
            }
            rows[parent].strokes.push(line(End::Top, End::Center));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use archival_sync::ui::{Kind, Node};

    fn node(row: u32, lane: u32, parents: &[u32]) -> Node {
        Node {
            id: row.to_string(),
            commit: String::new(),
            row,
            lane,
            parents: parents.to_vec(),
            machine: String::new(),
            user: String::new(),
            session: String::new(),
            time_ms: 0,
            kind: Kind::Edit,
            paths: 1,
            size: None,
            head: row == 0,
            on_main: lane == 0,
            tip: false,
            detached: false,
            deleted: false,
        }
    }

    fn graph(nodes: Vec<Node>) -> Graph {
        Graph {
            path: String::new(),
            folder: false,
            lanes: Vec::new(),
            nodes,
        }
    }

    #[test]
    fn an_edge_in_one_lane_runs_straight_through_the_rows_between() {
        let rows = rows(&graph(vec![
            node(0, 0, &[2]),
            node(1, 1, &[]),
            node(2, 0, &[]),
        ]));
        let line = |from, to| Stroke::Line {
            lane: 0,
            from,
            to,
            color: 0,
        };
        assert_eq!(rows[0].strokes, [line(End::Center, End::Bottom)]);
        assert_eq!(rows[1].strokes, [line(End::Top, End::Bottom)]);
        assert_eq!(rows[2].strokes, [line(End::Top, End::Center)]);
    }

    #[test]
    fn an_edge_between_lanes_bends_in_the_first_two_rows() {
        let nodes = vec![
            node(0, 1, &[3]),
            node(1, 0, &[]),
            node(2, 0, &[]),
            node(3, 0, &[]),
        ];
        let rows = rows(&graph(nodes));
        let bend = |half| Stroke::Bend {
            from: 1,
            to: 0,
            half,
            color: 1,
        };
        let line = |from, to| Stroke::Line {
            lane: 0,
            from,
            to,
            color: 1,
        };
        assert_eq!(rows[0].strokes, [bend(Half::Leaving)]);
        assert_eq!(
            rows[1].strokes,
            [bend(Half::Arriving), line(End::Center, End::Bottom)]
        );
        assert_eq!(rows[2].strokes, [line(End::Top, End::Bottom)]);
        assert_eq!(rows[3].strokes, [line(End::Top, End::Center)]);
    }

    #[test]
    fn a_bend_to_the_next_row_ends_at_the_parent() {
        let rows = rows(&graph(vec![node(0, 0, &[1]), node(1, 2, &[])]));
        let bend = |half| Stroke::Bend {
            from: 0,
            to: 2,
            half,
            color: 2,
        };
        assert_eq!(rows[0].strokes, [bend(Half::Leaving)]);
        assert_eq!(rows[1].strokes, [bend(Half::Arriving)]);
    }
}
