//! The analysis graph: one in-memory Grafeo database per scan.
//!
//! Every Grafeo call lives in this module, so a swap of the backend touches
//! only this file. Callers use dense logical ids ([`NodeIdx`], assigned in
//! insertion order, hence deterministic), never Grafeo ids. The graph is built
//! once, single-threaded, through [`GraphBuilder`], then read through typed
//! edge reads, a BFS witness helper and read-only Cypher.
//!
//! Names of labels, relationships and properties are in [`schema`].

pub mod schema;

use std::collections::BTreeMap;
use std::sync::Arc;

use grafeo::database::BatchEdge;
use grafeo::store::{ArcStr, PropertyKey, ReadView};
use grafeo::{Direction, GrafeoDB, Identity, NodeId, Role, Snapshot, Value};

/// Dense logical node id: the position of the node in insertion order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeIdx(pub u32);

/// A property value, as stored and as returned by queries.
#[derive(Clone, Debug, PartialEq)]
pub enum PropValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    /// A list of strings (e.g. `origins`); usable as `'x' IN n.prop` in Cypher.
    List(Vec<String>),
    /// A node or a map: its entries, keys sorted. A returned node carries its
    /// properties plus `_id` and `_labels`.
    Map(Vec<(String, PropValue)>),
    /// Anything else a query can return (paths...), rendered as text.
    Other(String),
}

impl From<bool> for PropValue {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}
impl From<i64> for PropValue {
    fn from(v: i64) -> Self {
        Self::Int(v)
    }
}
impl From<&str> for PropValue {
    fn from(v: &str) -> Self {
        Self::Str(v.to_owned())
    }
}
impl From<String> for PropValue {
    fn from(v: String) -> Self {
        Self::Str(v)
    }
}
impl From<Vec<String>> for PropValue {
    fn from(v: Vec<String>) -> Self {
        Self::List(v)
    }
}

impl PropValue {
    fn to_grafeo(&self) -> Value {
        match self {
            Self::Null => Value::Null,
            Self::Bool(b) => Value::from(*b),
            Self::Int(i) => Value::from(*i),
            Self::Float(f) => Value::from(*f),
            Self::Str(s) | Self::Other(s) => Value::from(s.as_str()),
            Self::Map(entries) => Value::Map(std::sync::Arc::new(
                entries
                    .iter()
                    .map(|(k, v)| (PropertyKey::new(k.as_str()), v.to_grafeo()))
                    .collect(),
            )),
            Self::List(items) => {
                Value::List(items.iter().map(|s| Value::from(s.as_str())).collect())
            }
        }
    }

    fn from_grafeo(value: &Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(b) => Self::Bool(*b),
            Value::Int64(i) => Self::Int(*i),
            Value::Float64(f) => Self::Float(*f),
            Value::String(s) => Self::Str(s.to_string()),
            Value::List(items) if items.iter().all(|v| matches!(v, Value::String(_))) => {
                Self::List(
                    items
                        .iter()
                        .filter_map(|v| match v {
                            Value::String(s) => Some(s.to_string()),
                            _ => None,
                        })
                        .collect(),
                )
            }
            Value::Map(map) => Self::Map(
                map.iter()
                    .map(|(k, v)| (k.as_str().to_owned(), Self::from_grafeo(v)))
                    .collect(),
            ),
            other => Self::Other(format!("{other:?}")),
        }
    }

    /// The value of `key` when this is a map or node.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&PropValue> {
        match self {
            Self::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Plain text of the value, for message placeholders.
    #[must_use]
    pub fn to_text(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(b) => b.to_string(),
            Self::Int(i) => i.to_string(),
            Self::Float(f) => f.to_string(),
            Self::Str(s) | Self::Other(s) => s.clone(),
            Self::List(items) => items.join(", "),
            Self::Map(entries) => entries
                .iter()
                .map(|(k, v)| format!("{k}={}", v.to_text()))
                .collect::<Vec<_>>()
                .join(", "),
        }
    }
}

/// Source position of a node: display path and 1-based line/column range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub file: String,
    pub line: i64,
    pub col: i64,
    pub end_line: i64,
    pub end_col: i64,
}

/// A node to add: labels (at least one), properties, optional location.
#[derive(Clone, Debug, Default)]
pub struct NodeSpec {
    pub labels: Vec<&'static str>,
    pub props: Vec<(&'static str, PropValue)>,
}

impl NodeSpec {
    #[must_use]
    pub fn new(labels: &[&'static str]) -> Self {
        Self {
            labels: labels.to_vec(),
            props: Vec::new(),
        }
    }

    #[must_use]
    pub fn prop(mut self, key: &'static str, value: impl Into<PropValue>) -> Self {
        self.props.push((key, value.into()));
        self
    }

    /// Adds the public location properties.
    #[must_use]
    pub fn located(self, at: &Location) -> Self {
        self.prop(schema::prop::FILE, at.file.as_str())
            .prop(schema::prop::LINE, at.line)
            .prop(schema::prop::COL, at.col)
            .prop(schema::prop::END_LINE, at.end_line)
            .prop(schema::prop::END_COL, at.end_col)
    }
}

/// Errors of the graph layer. Backend errors are flattened to text so no
/// Grafeo type leaks out of this module.
#[derive(Debug, thiserror::Error)]
pub enum GraphError {
    #[error("graph backend error: {0}")]
    Backend(String),
    #[error("query must be read-only (CREATE/SET/DELETE/MERGE... are rejected)")]
    NotReadOnly,
    #[error("node {0:?} is not in this graph")]
    UnknownNode(NodeIdx),
}

fn backend(e: impl std::fmt::Display) -> GraphError {
    GraphError::Backend(e.to_string())
}

type EdgeSpec = (
    NodeIdx,
    NodeIdx,
    &'static str,
    Vec<(&'static str, PropValue)>,
);

/// Raw Grafeo id as an index (dense: ids are assigned from 0 in a fresh database).
fn raw(id: NodeId) -> usize {
    usize::try_from(id.0).unwrap_or(usize::MAX)
}

/// Collects nodes and edges, then writes them to Grafeo in batches.
#[derive(Debug, Default)]
pub struct GraphBuilder {
    nodes: Vec<NodeSpec>,
    edges: Vec<EdgeSpec>,
}

impl GraphBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Nodes added so far (the id the next node gets).
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn add_node(&mut self, node: NodeSpec) -> NodeIdx {
        let idx = NodeIdx(u32::try_from(self.nodes.len()).unwrap_or(u32::MAX));
        self.nodes.push(node);
        idx
    }

    pub fn add_edge(&mut self, from: NodeIdx, to: NodeIdx, rel: &'static str) {
        self.edges.push((from, to, rel, Vec::new()));
    }

    pub fn add_edge_with(
        &mut self,
        from: NodeIdx,
        to: NodeIdx,
        rel: &'static str,
        props: Vec<(&'static str, PropValue)>,
    ) {
        self.edges.push((from, to, rel, props));
    }

    /// Writes everything to a fresh database.
    ///
    /// # Errors
    /// A node without labels, an edge with an unknown endpoint, or a backend failure.
    pub fn build(self) -> Result<AnalysisGraph, GraphError> {
        let t0 = std::time::Instant::now();
        // A property key allocates; the schema has a few dozen, so build each once.
        let keys =
            std::cell::RefCell::new(std::collections::HashMap::<&'static str, PropertyKey>::new());
        let key = |k: &'static str| {
            keys.borrow_mut()
                .entry(k)
                .or_insert_with(|| PropertyKey::from(k))
                .clone()
        };
        let db = GrafeoDB::new_in_memory();
        let mut ids = vec![NodeId(0); self.nodes.len()];
        // One batch per distinct label set; BTreeMap keeps the order deterministic.
        let mut groups: BTreeMap<Vec<&'static str>, Vec<usize>> = BTreeMap::new();
        for (i, node) in self.nodes.iter().enumerate() {
            if node.labels.is_empty() {
                return Err(backend("node without labels"));
            }
            let mut labels = node.labels.clone();
            labels.sort_unstable();
            groups.entry(labels).or_default().push(i);
        }
        for (labels, members) in groups {
            let props = members
                .iter()
                .map(|&i| {
                    self.nodes[i]
                        .props
                        .iter()
                        .map(|(k, v)| (key(k), v.to_grafeo()))
                        .collect()
                })
                .collect();
            let created = db
                .batch_create_nodes_with_labels(&labels, props)
                .map_err(backend)?;
            for (&i, id) in members.iter().zip(created) {
                ids[i] = id;
            }
        }
        let timing = std::env::var_os("AGENTCANARY_TIMING").is_some();
        if timing {
            eprintln!(
                "timing   graph nodes={} edges={} nodes-written {:.2}s",
                self.nodes.len(),
                self.edges.len(),
                t0.elapsed().as_secs_f64()
            );
        }
        let t1 = std::time::Instant::now();
        let mut batch = Vec::with_capacity(self.edges.len());
        for (from, to, rel, props) in &self.edges {
            let endpoint = |n: &NodeIdx| {
                ids.get(n.0 as usize)
                    .copied()
                    .ok_or(GraphError::UnknownNode(*n))
            };
            let mut edge = BatchEdge::new(endpoint(from)?, endpoint(to)?, *rel);
            edge.properties = props.iter().map(|(k, v)| (key(k), v.to_grafeo())).collect();
            batch.push(edge);
        }
        if timing {
            eprintln!(
                "timing   edge batch assembled {:.2}s",
                t1.elapsed().as_secs_f64()
            );
        }
        db.batch_create_edges(batch).map_err(backend)?;
        if timing {
            eprintln!("timing   edges written {:.2}s", t1.elapsed().as_secs_f64());
        }
        let max = ids.iter().map(|id| raw(*id)).max().map_or(0, |m| m + 1);
        let mut reverse = vec![u32::MAX; max];
        for (i, id) in ids.iter().enumerate() {
            reverse[raw(*id)] = u32::try_from(i).unwrap_or(u32::MAX);
        }
        Ok(AnalysisGraph {
            db: Arc::new(db),
            ids,
            reverse,
        })
    }
}

/// Rows returned by [`AnalysisGraph::query`].
#[derive(Clone, Debug, PartialEq)]
pub struct Rows {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<PropValue>>,
    /// True when more rows existed than the cap.
    pub truncated: bool,
}

/// The graph of one scan. Immutable once built.
pub struct AnalysisGraph {
    db: Arc<GrafeoDB>,
    ids: Vec<NodeId>,
    reverse: Vec<u32>,
}

impl std::fmt::Debug for AnalysisGraph {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnalysisGraph")
            .field("nodes", &self.ids.len())
            .finish_non_exhaustive()
    }
}

impl AnalysisGraph {
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.ids.len()
    }

    fn id(&self, n: NodeIdx) -> Result<NodeId, GraphError> {
        self.ids
            .get(n.0 as usize)
            .copied()
            .ok_or(GraphError::UnknownNode(n))
    }

    fn idx(&self, id: NodeId) -> Option<NodeIdx> {
        self.reverse
            .get(raw(id))
            .filter(|&&i| i != u32::MAX)
            .map(|&i| NodeIdx(i))
    }

    /// One property of a node (`None` when absent).
    ///
    /// # Errors
    /// Unknown node or backend failure.
    pub fn prop(&self, n: NodeIdx, key: &str) -> Result<Option<PropValue>, GraphError> {
        let node = self.db.get_node(self.id(n)?).map_err(backend)?;
        Ok(node
            .and_then(|node| node.properties.get(&PropertyKey::from(key)).cloned())
            .as_ref()
            .map(PropValue::from_grafeo))
    }

    /// The labels of a node, sorted.
    ///
    /// # Errors
    /// Unknown node or backend failure.
    pub fn labels(&self, n: NodeIdx) -> Result<Vec<String>, GraphError> {
        let mut labels = self
            .db
            .get_node_labels(self.id(n)?)
            .map_err(backend)?
            .unwrap_or_default();
        labels.sort();
        Ok(labels)
    }

    /// A consistent read view for edge reads and witness searches.
    ///
    /// # Errors
    /// Backend failure.
    pub fn snapshot(&self) -> Result<GraphSnapshot<'_>, GraphError> {
        let snap = self.db.snapshot().map_err(backend)?;
        let view = snap.view();
        Ok(GraphSnapshot {
            graph: self,
            snap,
            view,
        })
    }

    /// Runs a read-only Cypher query, keeping at most `max_rows` rows.
    ///
    /// Writes are rejected twice: a `statement_writes` pre-check and a
    /// `ReadOnly` session. Grafeo has no query timeout, so bound variable-length
    /// paths in the query itself.
    ///
    /// # Errors
    /// [`GraphError::NotReadOnly`] for a mutating statement; backend errors
    /// (syntax, unknown function...) otherwise.
    pub fn query(&self, cypher: &str, max_rows: usize) -> Result<Rows, GraphError> {
        let session = self.db.session_with_identity(
            Identity::new("agentcanary", [Role::ReadOnly]).with_external_access(false),
        );
        if session
            .statement_writes(cypher, "cypher")
            .map_err(backend)?
        {
            return Err(GraphError::NotReadOnly);
        }
        let result = session
            .execute_language(cypher, "cypher", None)
            .map_err(backend)?;
        let truncated = result.row_count() > max_rows;
        let rows = result
            .rows()
            .iter()
            .take(max_rows)
            .map(|row| row.iter().map(PropValue::from_grafeo).collect())
            .collect();
        Ok(Rows {
            columns: result.columns.clone(),
            rows,
            truncated,
        })
    }
}

/// Live typed edge reads at one consistent view.
pub struct GraphSnapshot<'g> {
    graph: &'g AnalysisGraph,
    snap: Snapshot,
    view: ReadView,
}

impl std::fmt::Debug for GraphSnapshot<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GraphSnapshot").finish_non_exhaustive()
    }
}

impl GraphSnapshot<'_> {
    fn neighbours(
        &self,
        n: NodeIdx,
        direction: Direction,
        rels: &[&str],
    ) -> Result<Vec<NodeIdx>, GraphError> {
        let types: Vec<ArcStr> = rels.iter().map(|r| ArcStr::from(*r)).collect();
        let mut out: Vec<NodeIdx> = self
            .snap
            .edges(self.graph.id(n)?, direction, &types, self.view)
            .map_err(backend)?
            .into_iter()
            .filter_map(|(other, _)| self.graph.idx(other))
            .collect();
        out.sort_unstable(); // deterministic whatever the backend order
        Ok(out)
    }

    /// Targets of the outgoing edges of the given types, sorted by id.
    ///
    /// # Errors
    /// Unknown node or backend failure.
    pub fn out(&self, n: NodeIdx, rels: &[&str]) -> Result<Vec<NodeIdx>, GraphError> {
        self.neighbours(n, Direction::Outgoing, rels)
    }

    /// Sources of the incoming edges of the given types, sorted by id.
    ///
    /// # Errors
    /// Unknown node or backend failure.
    pub fn incoming(&self, n: NodeIdx, rels: &[&str]) -> Result<Vec<NodeIdx>, GraphError> {
        self.neighbours(n, Direction::Incoming, rels)
    }

    /// Shortest witness path, walking `rels` edges backwards from `from`.
    ///
    /// Only nodes accepted by `allow` are crossed (`from` itself is always the
    /// start). The search stops at the first node accepted by `is_source`
    /// (`from` counts) and returns the path ordered source first, `from` last.
    /// Ties are broken by node id: neighbours are visited in id order and the
    /// first discoverer becomes the predecessor, so the result never depends
    /// on thread or backend order. `None` when no source is reachable.
    ///
    /// # Errors
    /// Unknown node or backend failure.
    pub fn witness_path(
        &self,
        from: NodeIdx,
        rels: &[&str],
        allow: impl Fn(NodeIdx) -> bool,
        is_source: impl Fn(NodeIdx) -> bool,
    ) -> Result<Option<Vec<NodeIdx>>, GraphError> {
        self.graph.id(from)?;
        witness_bfs(
            self.graph.ids.len(),
            from,
            |node| self.incoming(node, rels),
            allow,
            is_source,
        )
    }
}

/// Caller-provided buffers of [`witness_core`]; every slice has the node count as length
/// (`seen`, `pred`, `queue`, `path`), so the core allocates nothing and Kani can use arrays.
pub(crate) struct Scratch<'a> {
    pub(crate) seen: &'a mut [bool],
    pub(crate) pred: &'a mut [Option<NodeIdx>],
    pub(crate) queue: &'a mut [NodeIdx],
    pub(crate) path: &'a mut [NodeIdx],
}

/// BFS core, shared by production ([`witness_bfs`], `Vec` buffers) and the Kani proof (arrays):
/// the same code is verified. Returns the length of the path written to `scratch.path`
/// (source first, `from` last), or `None` when no source is reachable through allowed nodes.
pub(crate) fn witness_core<E, I: IntoIterator<Item = NodeIdx>>(
    from: NodeIdx,
    scratch: &mut Scratch<'_>,
    mut incoming: impl FnMut(NodeIdx) -> Result<I, E>,
    allow: impl Fn(NodeIdx) -> bool,
    is_source: impl Fn(NodeIdx) -> bool,
) -> Result<Option<usize>, E> {
    scratch.seen[from.0 as usize] = true;
    scratch.queue[0] = from;
    let (mut head, mut tail) = (0, 1);
    while head < tail {
        let node = scratch.queue[head];
        head += 1;
        if is_source(node) {
            let mut len = 1;
            scratch.path[0] = node;
            let mut cur = node;
            // `pred` points toward `from`, so the walk already runs source -> from.
            while let Some(p) = scratch.pred[cur.0 as usize] {
                scratch.path[len] = p;
                len += 1;
                cur = p;
            }
            return Ok(Some(len));
        }
        for prev in incoming(node)? {
            if !scratch.seen[prev.0 as usize] && allow(prev) {
                scratch.seen[prev.0 as usize] = true;
                scratch.pred[prev.0 as usize] = Some(node);
                scratch.queue[tail] = prev;
                tail += 1;
            }
        }
    }
    Ok(None)
}

/// Pure core of [`GraphSnapshot::witness_path`]: BFS over `incoming` edges of
/// a graph of `len` nodes, no backend involved. Allocates the buffers of [`witness_core`].
pub(crate) fn witness_bfs<E>(
    len: usize,
    from: NodeIdx,
    incoming: impl FnMut(NodeIdx) -> Result<Vec<NodeIdx>, E>,
    allow: impl Fn(NodeIdx) -> bool,
    is_source: impl Fn(NodeIdx) -> bool,
) -> Result<Option<Vec<NodeIdx>>, E> {
    let mut seen = vec![false; len];
    let mut pred = vec![None; len];
    let mut queue = vec![from; len];
    let mut path = vec![from; len];
    let mut scratch = Scratch {
        seen: &mut seen,
        pred: &mut pred,
        queue: &mut queue,
        path: &mut path,
    };
    let found = witness_core(from, &mut scratch, incoming, allow, is_source)?;
    path.truncate(found.unwrap_or(0));
    Ok(found.map(|_| path))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::many_single_char_names
)]
mod tests {
    use super::schema::{label, prop, rel};
    use super::*;

    fn value(b: &mut GraphBuilder, name: &str, origins: &[&str]) -> NodeIdx {
        b.add_node(NodeSpec::new(&[label::VALUE]).prop(prop::NAME, name).prop(
            prop::ORIGINS,
            origins.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
        ))
    }

    #[test]
    fn builds_and_reads_back_props_labels_and_location() {
        let mut b = GraphBuilder::new();
        let at = Location {
            file: "a.py".into(),
            line: 3,
            col: 5,
            end_line: 3,
            end_col: 9,
        };
        let call = b.add_node(
            NodeSpec::new(&[label::CALL, label::SINK])
                .located(&at)
                .prop(prop::CALLEE, "os.system")
                .prop(prop::RESOLVED, true),
        );
        let g = b.build().unwrap();
        assert_eq!(g.node_count(), 1);
        assert_eq!(g.prop(call, prop::LINE).unwrap(), Some(PropValue::Int(3)));
        assert_eq!(
            g.prop(call, prop::END_COL).unwrap(),
            Some(PropValue::Int(9))
        );
        assert_eq!(
            g.prop(call, prop::FILE).unwrap(),
            Some(PropValue::Str("a.py".into()))
        );
        assert_eq!(
            g.prop(call, prop::RESOLVED).unwrap(),
            Some(PropValue::Bool(true))
        );
        assert_eq!(g.prop(call, "missing").unwrap(), None);
        assert_eq!(g.labels(call).unwrap(), vec!["Call", "Sink"]);
        assert!(matches!(
            g.prop(NodeIdx(9), "x"),
            Err(GraphError::UnknownNode(_))
        ));
    }

    #[test]
    fn typed_edge_reads_filter_by_relationship_and_direction() {
        let mut b = GraphBuilder::new();
        let v: Vec<_> = (0..4)
            .map(|i| value(&mut b, &format!("v{i}"), &[]))
            .collect();
        b.add_edge(v[0], v[2], rel::FLOWS_TO);
        b.add_edge(v[0], v[1], rel::FLOWS_TO);
        b.add_edge(v[0], v[3], rel::CFG);
        b.add_edge_with(v[1], v[2], rel::FLOWS_TO, vec![(prop::POS, 1_i64.into())]);
        let g = b.build().unwrap();
        let s = g.snapshot().unwrap();
        assert_eq!(s.out(v[0], &[rel::FLOWS_TO]).unwrap(), vec![v[1], v[2]]);
        assert_eq!(s.out(v[0], &[rel::CFG]).unwrap(), vec![v[3]]);
        assert_eq!(s.out(v[0], &[rel::FLOWS_TO, rel::CFG]).unwrap().len(), 3);
        assert_eq!(
            s.incoming(v[2], &[rel::FLOWS_TO]).unwrap(),
            vec![v[0], v[1]]
        );
        assert_eq!(s.incoming(v[0], &[rel::FLOWS_TO]).unwrap().len(), 0);
    }

    #[test]
    fn witness_is_shortest_filtered_and_deterministic() {
        // src -> a -> b -> sink (long), src -> sink (short, but through `blocked`).
        let mut b = GraphBuilder::new();
        let src = value(&mut b, "src", &["model-output"]);
        let a = value(&mut b, "a", &["model-output"]);
        let mid = value(&mut b, "b", &["model-output"]);
        let blocked = value(&mut b, "blocked", &[]);
        let sink = value(&mut b, "sink", &["model-output"]);
        for (x, y) in [
            (src, a),
            (a, mid),
            (mid, sink),
            (src, blocked),
            (blocked, sink),
        ] {
            b.add_edge(x, y, rel::FLOWS_TO);
        }
        let g = b.build().unwrap();
        let s = g.snapshot().unwrap();
        let is_src = |n: NodeIdx| n == src;
        // Unfiltered: the 2-hop route via `blocked` wins.
        let p = s
            .witness_path(sink, &[rel::FLOWS_TO], |_| true, is_src)
            .unwrap();
        assert_eq!(p, Some(vec![src, blocked, sink]));
        // Filtered on origin: only the long route remains.
        let p = s
            .witness_path(sink, &[rel::FLOWS_TO], |n| n != blocked, is_src)
            .unwrap();
        assert_eq!(p, Some(vec![src, a, mid, sink]));
        // Unreachable source.
        assert_eq!(
            s.witness_path(sink, &[rel::FLOWS_TO], |_| false, is_src)
                .unwrap(),
            None
        );
        // The start itself may be the source.
        assert_eq!(
            s.witness_path(src, &[rel::FLOWS_TO], |_| true, is_src)
                .unwrap(),
            Some(vec![src])
        );
    }

    #[test]
    fn witness_ties_break_by_node_id_and_survive_cycles() {
        // Two equal-length routes; the lower id wins every time, with a cycle around.
        let mut b = GraphBuilder::new();
        let src = value(&mut b, "src", &[]);
        let lo = value(&mut b, "lo", &[]);
        let hi = value(&mut b, "hi", &[]);
        let sink = value(&mut b, "sink", &[]);
        for (x, y) in [(src, hi), (src, lo), (lo, sink), (hi, sink), (sink, src)] {
            b.add_edge(x, y, rel::FLOWS_TO);
        }
        let g = b.build().unwrap();
        for _ in 0..5 {
            let s = g.snapshot().unwrap();
            let p = s
                .witness_path(sink, &[rel::FLOWS_TO], |_| true, |n| n == src)
                .unwrap();
            assert_eq!(p, Some(vec![src, lo, sink]));
        }
    }

    #[test]
    fn cypher_returns_rows_and_caps_them() {
        let mut b = GraphBuilder::new();
        for i in 0..5 {
            value(&mut b, &format!("v{i}"), &[]);
        }
        let g = b.build().unwrap();
        let r = g
            .query("MATCH (v:Value) RETURN v.name AS name ORDER BY name", 100)
            .unwrap();
        assert_eq!(r.columns, vec!["name"]);
        assert_eq!(r.rows.len(), 5);
        assert_eq!(r.rows[0], vec![PropValue::Str("v0".into())]);
        assert!(!r.truncated);
        let r = g.query("MATCH (v:Value) RETURN v.name AS name", 2).unwrap();
        assert_eq!(r.rows.len(), 2);
        assert!(r.truncated);
    }

    #[test]
    fn mutating_cypher_is_rejected() {
        let mut b = GraphBuilder::new();
        value(&mut b, "v", &[]);
        let g = b.build().unwrap();
        for q in [
            "CREATE (n:X)",
            "MATCH (v:Value) SET v.name = 'x'",
            "MATCH (v:Value) DELETE v",
            "MATCH (v:Value) DETACH DELETE v",
        ] {
            assert!(
                matches!(g.query(q, 10), Err(GraphError::NotReadOnly)),
                "{q} must be rejected"
            );
        }
        // The graph is untouched.
        assert_eq!(
            g.query("MATCH (n) RETURN count(*) AS c", 1).unwrap().rows[0],
            vec![PropValue::Int(1)]
        );
    }

    #[test]
    fn list_property_works_with_in_operator() {
        let mut b = GraphBuilder::new();
        value(&mut b, "tainted", &["model-output", "user-input"]);
        value(&mut b, "clean", &[]);
        value(&mut b, "other", &["env"]);
        let g = b.build().unwrap();
        let r = g
            .query(
                "MATCH (v:Value) WHERE 'model-output' IN v.origins RETURN v.name AS name",
                10,
            )
            .unwrap();
        assert_eq!(r.rows, vec![vec![PropValue::Str("tainted".into())]]);
        // The list comes back as a list.
        let r = g
            .query(
                "MATCH (v:Value {name: 'tainted'}) RETURN v.origins AS o",
                10,
            )
            .unwrap();
        assert_eq!(
            r.rows[0][0],
            PropValue::List(vec!["model-output".into(), "user-input".into()])
        );
    }

    #[test]
    fn multi_label_node_is_queryable_by_either_label() {
        let mut b = GraphBuilder::new();
        b.add_node(NodeSpec::new(&[label::CALL, label::SINK]).prop(prop::KIND, "shell"));
        b.add_node(NodeSpec::new(&[label::CALL]).prop(prop::KIND, "plain"));
        let g = b.build().unwrap();
        let count = |q: &str| g.query(q, 10).unwrap().rows[0][0].clone();
        assert_eq!(
            count("MATCH (n:Call) RETURN count(*) AS c"),
            PropValue::Int(2)
        );
        assert_eq!(
            count("MATCH (n:Sink) RETURN count(*) AS c"),
            PropValue::Int(1)
        );
        assert_eq!(
            count("MATCH (n:Call:Sink) RETURN count(*) AS c"),
            PropValue::Int(1)
        );
    }

    #[test]
    fn cypher_traverses_edges_by_relationship_type() {
        let mut b = GraphBuilder::new();
        let x = value(&mut b, "x", &[]);
        let y = value(&mut b, "y", &[]);
        b.add_edge(x, y, rel::FLOWS_TO);
        let g = b.build().unwrap();
        let r = g
            .query(
                "MATCH (a:Value)-[:FLOWS_TO]->(b:Value) RETURN a.name AS a, b.name AS b",
                10,
            )
            .unwrap();
        assert_eq!(
            r.rows,
            vec![vec![PropValue::Str("x".into()), PropValue::Str("y".into())]]
        );
    }
}
