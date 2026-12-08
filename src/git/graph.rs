//! The lanes of the history's graph: which column each commit's node is
//! in, and which lines run past it, worked out from the commits' parents
//! alone. The history lists parents after all their children
//! (`--topo-order`), a page at a time; the graph is extended page by page.

use super::Commit;

/// The most lanes a row draws: a bit each of a row's masks. Lanes past it
/// are kept track of, and left out of the rows.
pub(crate) const MOST_LANES: usize = u8::BITS as usize;

/// A row of the graph: bit `i` of a mask is lane `i`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct GraphRow {
    /// The lane its commit's node is in: none where that is a lane past
    /// the last one drawn.
    pub lane: Option<u8>,
    /// Lanes with a line from the row's top to its middle, and from its
    /// middle to its bottom.
    pub above: u8,
    pub below: u8,
    /// Lanes other than `lane` joined to the node by a line across the
    /// middle: a branch that ends in it, or a parent it has elsewhere.
    pub joins: u8,
}

/// The graph of the commits listed so far.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Graph {
    pub rows: Vec<GraphRow>,
    /// Lanes its widest row uses, at most [`MOST_LANES`].
    pub width: u8,
    /// What each lane waits for: the id of the commit that continues it.
    open: Vec<Option<String>>,
}

/// Lane `lane`'s bit of a mask: none for a lane that is not drawn.
const fn bit(lane: usize) -> u8 {
    if lane < MOST_LANES { 1 << lane } else { 0 }
}

impl Graph {
    /// Adds the rows of `commits`, the next ones listed.
    pub(crate) fn extend(&mut self, commits: &[Commit]) {
        self.rows.reserve(commits.len());
        for commit in commits {
            let row = self.next(commit);
            // A node that is not drawn has its joins run to the far edge.
            let wide = match row.lane {
                Some(lane) => {
                    let used = row.above | row.below | row.joins | bit(lane.into());
                    u8::BITS - used.leading_zeros()
                }
                None => u8::BITS,
            };
            // At most `u8::BITS`.
            self.width = self.width.max(wide as u8);
            self.rows.push(row);
        }
    }

    fn mask(&self) -> u8 {
        self.open
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.is_some())
            .fold(0, |mask, (lane, _)| mask | bit(lane))
    }

    /// The first lane free, made when there is none.
    fn free(&mut self) -> usize {
        self.open
            .iter()
            .position(Option::is_none)
            .unwrap_or_else(|| {
                self.open.push(None);
                self.open.len() - 1
            })
    }

    fn holding(&self, id: &str) -> Option<usize> {
        self.open
            .iter()
            .position(|slot| slot.as_deref() == Some(id))
    }

    fn next(&mut self, commit: &Commit) -> GraphRow {
        let above = self.mask();
        let mut joins = 0;
        // Every lane that waits for it ends in it; it goes on in the first.
        let mut lane = None;
        for (at, slot) in self.open.iter_mut().enumerate() {
            if slot.as_deref() == Some(commit.id.as_str()) {
                *slot = None;
                if lane.is_none() {
                    lane = Some(at);
                } else {
                    joins |= bit(at);
                }
            }
        }
        let lane = lane.unwrap_or_else(|| self.free());
        let mut parents = commit.parents.iter();
        if let Some(first) = parents.next() {
            match self.holding(first) {
                Some(at) => joins |= bit(at),
                None => self.open[lane] = Some(first.clone()),
            }
        }
        for parent in parents {
            let at = match self.holding(parent) {
                Some(at) => at,
                None => {
                    let at = self.free();
                    self.open[at] = Some(parent.clone());
                    at
                }
            };
            joins |= bit(at);
        }
        let below = self.mask();
        while self.open.last().is_some_and(Option::is_none) {
            self.open.pop();
        }
        GraphRow {
            // Less than `MOST_LANES`, which a `u8` holds.
            lane: (lane < MOST_LANES).then_some(lane as u8),
            above,
            below,
            joins: joins & !bit(lane),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(id: &str, parents: &[&str]) -> Commit {
        Commit {
            id: id.to_owned(),
            parents: parents.iter().map(|&parent| parent.to_owned()).collect(),
            ..Commit::default()
        }
    }

    fn graph(commits: &[Commit]) -> Graph {
        let mut graph = Graph::default();
        graph.extend(commits);
        graph
    }

    fn rows(graph: &Graph) -> Vec<(Option<u8>, u8, u8, u8)> {
        graph
            .rows
            .iter()
            .map(|row| (row.lane, row.above, row.below, row.joins))
            .collect()
    }

    #[test]
    fn a_merge_forks_into_two_lanes_and_they_join_again() {
        let commits = [
            commit("M", &["A", "B"]),
            commit("A", &["C"]),
            commit("B", &["C"]),
            commit("C", &[]),
        ];
        let graph = graph(&commits);
        assert_eq!(
            rows(&graph),
            [
                (Some(0), 0b00, 0b11, 0b10),
                (Some(0), 0b11, 0b11, 0),
                (Some(1), 0b11, 0b01, 0b01),
                (Some(0), 0b01, 0, 0),
            ]
        );
        assert_eq!(graph.width, 2);

        // Page by page, it is the same graph.
        let mut paged = Graph::default();
        paged.extend(&commits[..2]);
        paged.extend(&commits[2..]);
        assert_eq!(paged, graph);
    }

    #[test]
    fn a_line_of_commits_is_one_lane() {
        let graph = graph(&[commit("C", &["B"]), commit("B", &["A"]), commit("A", &[])]);
        assert!(graph.rows.iter().all(|row| row.lane == Some(0)));
        assert_eq!(graph.width, 1);
    }

    #[test]
    fn a_merge_of_three_forks_into_a_lane_for_each_parent() {
        let graph = graph(&[
            commit("M", &["A", "B", "C"]),
            commit("A", &[]),
            commit("B", &[]),
            commit("C", &[]),
        ]);
        assert_eq!(
            rows(&graph),
            [
                (Some(0), 0b000, 0b111, 0b110),
                (Some(0), 0b111, 0b110, 0),
                (Some(1), 0b110, 0b100, 0),
                (Some(2), 0b100, 0b000, 0),
            ]
        );
        assert_eq!(graph.width, 3);
    }

    #[test]
    fn a_branch_whose_parent_another_lane_waits_for_joins_that_lane() {
        // Two branches made from `P`: the second one's tip has no lane of
        // its own to go on in, it ends in the first one's.
        let graph = graph(&[commit("X", &["P"]), commit("Y", &["P"]), commit("P", &[])]);
        assert_eq!(
            rows(&graph),
            [
                (Some(0), 0b00, 0b01, 0),
                (Some(1), 0b01, 0b01, 0b01),
                (Some(0), 0b01, 0b00, 0),
            ]
        );
        assert_eq!(graph.width, 2);
    }

    #[test]
    fn a_commit_in_a_lane_past_the_last_drawn_has_no_node() {
        // A merge of ten: its parents wait in lanes 0 to 9, of which the
        // rows have eight.
        let parents: Vec<String> = (0..10).map(|parent| format!("P{parent}")).collect();
        let named: Vec<&str> = parents.iter().map(String::as_str).collect();
        let mut commits = vec![commit("M", &named)];
        commits.extend(named.iter().map(|&parent| commit(parent, &[])));
        let graph = graph(&commits);
        assert_eq!(graph.width, 8);
        assert_eq!(rows(&graph)[0], (Some(0), 0, 0xff, 0xfe));
        // The eighth parent is in the last lane drawn; the ninth and the
        // tenth are in none.
        assert_eq!(rows(&graph)[8], (Some(7), 0x80, 0, 0));
        assert_eq!(rows(&graph)[9], (None, 0, 0, 0));
        assert_eq!(rows(&graph)[10], (None, 0, 0, 0));
    }
}
