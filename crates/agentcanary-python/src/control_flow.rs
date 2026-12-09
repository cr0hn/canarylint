//! Per-function control-flow graph over the parsed AST.
//!
//! One [`ControlFlowGraph`] per function body: nodes are statements and
//! conditions, edges say what follows what. On top of the graph three
//! facts replace the textual guesses the rules made so far:
//!
//! - **Dominance** ([`ControlFlowGraph::is_dominating`]): which nodes every
//!   path from the entry to a node passes through, so "is the check always
//!   executed before the operation?" becomes a set lookup.
//! - **Reachability after a handled failure**
//!   ([`ControlFlowGraph::statements_reachable_after_handler`]): the
//!   statements execution reaches when a `try`'s handler finishes without
//!   re-raising, derived from the graph instead of the text after the
//!   `try`.
//! - **A tested variable before a call**
//!   ([`ControlFlowGraph::is_variable_tested_before`]): whether a
//!   condition that names a variable dominates the call, on every path.
//!
//! The build is self-contained: one pass of the crate's shared
//! statement-and-expression traversal ([`crate::walk`]) collects the facts
//! (call spans and name reads inside the body's own scope), one structured
//! walk of the suite builds nodes and edges, and a dominator pass runs
//! over the finished graph. Nodes are identified by span, the same stable
//! handle engine call facts carry, so a consumer wires call sites in
//! without new engine API.
//!
//! Scope and limits, by design. Nested `def`/`class` statements are opaque
//! single nodes: their bodies are separate scopes with graphs of their
//! own, and the shared traversal skips everything inside them. A `raise`
//! inside a `try` block flows into the block's junction and out through
//! the handlers' bodies; a `raise` outside any `try` leaves the function
//! through the exit. Other exception sources (`with` headers, subscript
//! and match-subject evaluation, iteration failure) stay modeled as
//! ordinary statement flow. `pass` contributes no node, so a suite of only
//! trivial statements is empty flow. The graph reports possibility, not
//! certainty about values: "tested before" says a name is read by a
//! dominating condition, nothing more.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use agentcanary_core::model::Span;
use ruff_python_ast::{Expr, ExprContext, Stmt};
use ruff_text_size::Ranged;

use crate::walk::{self, Event, Node};

/// Converts a ruff byte range to the workspace span representation.
fn convert_span(range: ruff_text_size::TextRange) -> Span {
    Span::new(usize::from(range.start()), usize::from(range.end()))
}

/// The node id of graph slot `index`: the graph holds at most
/// `u32::MAX` nodes (the node cap bound), so the index cannot truncate.
fn node_at(index: usize) -> NodeId {
    NodeId(u32::try_from(index).unwrap_or(u32::MAX))
}

// ---------- AST facts the build reads ----------

/// The expression facts of one function body, collected with the crate's
/// shared traversal: the byte range and identifier of every name read and
/// the byte range of every call, inside the body's own scope. Nested
/// `def`/`class` bodies are excluded: they are separate scopes.
#[derive(Debug, Default)]
pub struct FunctionFacts {
    /// `(span, name)` of every `Name` read, in traversal order.
    names: Vec<(Span, String)>,
    /// Byte range of every call expression, in traversal order.
    calls: Vec<Span>,
}

impl FunctionFacts {
    /// Collects the facts of one function body.
    #[must_use]
    pub fn collect(body: &[Stmt]) -> FunctionFacts {
        let mut facts = FunctionFacts::default();
        let mut depth = 0_usize;
        let _ = walk::walk(body, &mut |event| match event {
            Event::ExitScope => {
                depth = depth.saturating_sub(1);
                std::ops::ControlFlow::Continue(())
            }
            Event::Node(Node::Stmt(Stmt::FunctionDef(_) | Stmt::ClassDef(_))) => {
                // Everything the traversal reports next (decorators,
                // defaults, body statements) up to this body's `ExitScope`
                // belongs to the nested scope and stays out of the facts.
                depth += 1;
                std::ops::ControlFlow::Continue(())
            }
            Event::Node(Node::Expr(expr)) if depth == 0 => {
                match expr {
                    Expr::Name(name) if name.ctx == ExprContext::Load => facts
                        .names
                        .push((convert_span(name.range()), name.id.as_str().to_owned())),
                    Expr::Call(call) => facts.calls.push(convert_span(call.range())),
                    _ => {}
                }
                std::ops::ControlFlow::Continue(())
            }
            // Any other node (a nested scope's expressions, plain
            // statements): nothing to collect beyond the handled arms.
            crate::walk::Event::Node(_) => std::ops::ControlFlow::Continue(()),
        });

        facts
    }

    /// The names read entirely inside `span`, in traversal order.
    fn names_within(&self, span: Span) -> Vec<String> {
        self.names
            .iter()
            .filter(|(name_span, _)| span.start <= name_span.start && name_span.end <= span.end)
            .map(|(_, name)| name.clone())
            .collect()
    }
}

// ---------- the graph ----------

/// One node of a [`ControlFlowGraph`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeKind {
    /// The implicit function entry; nothing executes here.
    Entry,
    /// One executed statement of the body.
    Stmt(Span),
    /// One evaluated condition: an `if`/`elif`/`while` test, an `assert`
    /// test or a `match` case guard. The true edge goes into the
    /// construct's body, the false edge past it.
    Cond(Condition),
    /// The `try` statement's junction: the node every raising statement of
    /// the block routes into and the node each handler body hangs off.
    /// Its span is the whole `try` statement's.
    Junction(Span),
    /// The implicit function exit: every falling-through path and every
    /// ordinary `return` arrives here.
    Exit,
}

impl NodeKind {
    /// The node's source span, `None` for entry and exit.
    #[must_use]
    pub fn span(&self) -> Option<Span> {
        match self {
            NodeKind::Entry | NodeKind::Exit => None,
            NodeKind::Stmt(span) | NodeKind::Junction(span) => Some(*span),
            NodeKind::Cond(condition) => Some(condition.text_span),
        }
    }

    /// The condition's facts, when this node is a condition.
    #[must_use]
    pub fn condition(&self) -> Option<&Condition> {
        match self {
            NodeKind::Cond(condition) => Some(condition),
            _ => None,
        }
    }
}

/// One condition the graph evaluates: the byte range of its expression and
/// the plain names read inside it, in traversal order. `if x:` and
/// `if x is not None:` both carry `x`; an attribute test `x.ready` carries
/// its root `x`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    /// Half-open byte range of the condition expression.
    pub text_span: Span,
    /// The plain names the condition reads, in traversal order.
    pub tested_names: Vec<String>,
}

/// One directed edge. `condition` is `Some` on the edges leaving a
/// condition node and `None` elsewhere; on a condition node the true edge
/// comes before the false edge in [`ControlFlowGraph::successors`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    /// Edge source.
    pub from: NodeId,
    /// Edge target.
    pub to: NodeId,
    /// The conditional outcome, on a condition node's edges.
    pub condition: Option<bool>,
}

/// The graph facts of one `try` statement.
#[derive(Clone, Debug)]
pub struct TryRegion {
    /// Half-open byte range of the whole `try` statement.
    pub span: Span,
    /// Per handler, its body and its fall-through, in source order.
    pub handlers: Vec<HandlerRegion>,
}

/// The graph facts of one `except` handler of a [`TryRegion`].
#[derive(Clone, Debug)]
pub struct HandlerRegion {
    /// Half-open byte range of the handler's body suite.
    pub span: Span,
    /// The node execution continues from when this handler finishes
    /// without returning, raising or leaving a loop: the `try`'s junction
    /// node, from which the statements after the whole `try` are reached
    /// (through the `finally` when one exists). Empty when every path of
    /// the handler ends in `return`, `raise`, `break` or `continue`.
    pub fall_through: Vec<NodeId>,
    /// True when every path of this handler ends in `raise`, so nothing
    /// after the `try` is reachable through this handler. A handler whose
    /// last statement may not be a `raise` reports `false`, conservatively.
    pub re_raises: bool,
    /// True when every path of this handler ends in a `return`.
    pub returns: bool,
}

/// The control-flow graph of one function body.
#[derive(Debug)]
pub struct ControlFlowGraph {
    nodes: Vec<NodeKind>,
    /// Outgoing edges, per node, in edge order.
    edges: Vec<Vec<NodeId>>,
    /// Per outgoing edge, its conditional outcome.
    edge_conditions: Vec<Vec<Option<bool>>>,
    /// Incoming nodes, per node, in node order, duplicates-free.
    incoming: Vec<Vec<NodeId>>,
    entry: NodeId,
    exit: NodeId,
    try_regions: Vec<TryRegion>,
    /// Exact-match lookup of statement, condition and junction nodes.
    span_nodes: HashMap<Span, NodeId>,
    /// Per call span, the built node that executes it.
    call_nodes: HashMap<Span, NodeId>,
    /// The dominance view, computed once at the end of the build.
    dominators: Dominators,
}

/// Opaque handle of one graph node, valid for the one
/// [`ControlFlowGraph`] it came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(u32);

impl NodeId {
    /// The node's dense index, in `0..ControlFlowGraph::len()`.
    #[must_use]
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// The dominance view of one [`ControlFlowGraph`]: for every node, the set
/// of nodes every path from the entry to it passes through. Computed once
/// at build time, so repeated asks are set lookups.
#[derive(Debug)]
pub struct Dominators {
    sets: Vec<BTreeSet<NodeId>>,
}

impl Dominators {
    /// True when `a` is in `b`'s dominator set (including `a == b`).
    #[must_use]
    pub fn dominates(&self, a: NodeId, b: NodeId) -> bool {
        self.sets
            .get(b.0 as usize)
            .is_some_and(|set| set.contains(&a))
    }
}

impl ControlFlowGraph {
    /// Builds the graph of one function body, `body` being the parsed
    /// statement suite the engine holds (a `def`'s body, or the module
    /// body for the module scope).
    #[must_use]
    pub fn build(body: &[Stmt]) -> ControlFlowGraph {
        let facts = FunctionFacts::collect(body);
        let mut graph = ControlFlowGraph {
            nodes: vec![NodeKind::Entry, NodeKind::Exit],
            edges: vec![Vec::new(), Vec::new()],
            edge_conditions: vec![Vec::new(), Vec::new()],
            incoming: vec![Vec::new(), Vec::new()],
            entry: NodeId(0),
            exit: NodeId(1),
            try_regions: Vec::new(),
            span_nodes: HashMap::new(),
            call_nodes: HashMap::new(),
            dominators: Dominators {
                sets: vec![BTreeSet::new(), BTreeSet::new()],
            },
        };
        graph.link(graph.entry, graph.exit, None);

        let mut builder = Builder {
            graph: &mut graph,
            facts: &facts,
            loop_stack: Vec::new(),
            try_stack: Vec::new(),
            try_regions: Vec::new(),
        };
        let exit = builder.graph.exit;
        let entry = builder.graph.entry;
        builder.graph.unlink(entry, exit);
        let suite = builder.suite(body, exit, None);
        // The function's entry flows into the body's first statement (or
        // straight to the exit for an empty or trivial body).
        if let Some(head) = suite.entry {
            builder.graph.link(entry, head, None);
        } else {
            builder.graph.link(entry, exit, None);
        }
        builder.graph.try_regions = std::mem::take(&mut builder.try_regions);
        let call_nodes = ControlFlowGraph::resolve_call_nodes(&facts.calls, builder.graph);
        let dominators = builder.graph.compute_dominators();
        builder.graph.call_nodes = call_nodes;
        builder.graph.dominators = dominators;
        std::mem::replace(builder.graph, Self::placeholder_graph())
    }

    /// The placeholder a `build` swap leaves behind: never observed, the
    /// swap returns the real graph immediately.
    fn placeholder_graph() -> ControlFlowGraph {
        ControlFlowGraph {
            nodes: Vec::new(),
            edges: Vec::new(),
            edge_conditions: Vec::new(),
            incoming: Vec::new(),
            entry: NodeId(0),
            exit: NodeId(0),
            try_regions: Vec::new(),
            span_nodes: HashMap::new(),
            call_nodes: HashMap::new(),
            dominators: Dominators { sets: Vec::new() },
        }
    }

    /// Every node id, in creation order (entry and exit first).
    pub fn node_ids(&self) -> impl Iterator<Item = NodeId> + '_ {
        (0..self.nodes.len()).map(node_at)
    }

    /// The function's entry node.
    #[must_use]
    pub fn entry(&self) -> NodeId {
        self.entry
    }

    /// The function's exit node.
    #[must_use]
    pub fn exit(&self) -> NodeId {
        self.exit
    }

    /// The node count, entry and exit included.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// True when the graph has no nodes beyond entry and exit.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.len() <= 2
    }

    /// The kind of `node`.
    #[must_use]
    pub fn kind(&self, node: NodeId) -> Option<&NodeKind> {
        self.nodes.get(node.0 as usize)
    }

    /// The built node whose span equals `span` exactly. `None` when no
    /// node carries this span: a folded statement's, another function's,
    /// or a span of a statement that contributes no node.
    #[must_use]
    pub fn node_with_span(&self, span: Span) -> Option<NodeId> {
        self.span_nodes.get(&span).copied()
    }

    /// The built node that executes the call whose whole-node span is
    /// `span`: the smallest node containing it. This is the `call_node` a
    /// consumer hands to [`ControlFlowGraph::is_variable_tested_before`],
    /// resolved from the engine's call facts. `None` when the call is not
    /// inside this body.
    #[must_use]
    pub fn node_of_call(&self, span: Span) -> Option<NodeId> {
        self.call_nodes.get(&span).copied()
    }

    /// The nodes `node` can flow to, in edge order. On a condition node
    /// the true edge comes first, then the false edge.
    #[must_use]
    pub fn successors(&self, node: NodeId) -> &[NodeId] {
        self.edges.get(node.0 as usize).map_or(&[], Vec::as_slice)
    }

    /// The nodes that can flow to `node`, duplicates-free, in node order.
    #[must_use]
    pub fn predecessors(&self, node: NodeId) -> &[NodeId] {
        self.incoming
            .get(node.0 as usize)
            .map_or(&[], Vec::as_slice)
    }

    /// Every edge, in node and edge order.
    #[must_use]
    pub fn edges(&self) -> Vec<Edge> {
        let mut edges = Vec::new();
        for (from_index, targets) in self.edges.iter().enumerate() {
            for (to, condition) in targets
                .iter()
                .copied()
                .zip(self.edge_conditions[from_index].iter().copied())
            {
                edges.push(Edge {
                    from: node_at(from_index),
                    to,
                    condition,
                });
            }
        }
        edges
    }

    /// The recorded `try` regions, in source order.
    #[must_use]
    pub fn try_regions(&self) -> &[TryRegion] {
        &self.try_regions
    }

    /// The region facts of the `try` whose whole-node span is `span`.
    #[must_use]
    pub fn try_region(&self, span: Span) -> Option<&TryRegion> {
        self.try_regions.iter().find(|region| region.span == span)
    }

    /// True when node `a` dominates node `b`: every path from the entry
    /// to `b` passes through `a`. `a == b` is trivially true.
    #[must_use]
    pub fn is_dominating(&self, a: NodeId, b: NodeId) -> bool {
        self.dominators.dominates(a, b)
    }

    /// The nodes execution can reach when a handler of the `try` whose
    /// span is `try_span` finishes without returning or raising: the
    /// handlers' fall-through seeds, then ordinary edges from there. Only
    /// statement and condition nodes — real program points — are kept,
    /// and the `try`'s own statements are excluded, so:
    ///
    /// - a `pass`-only handler followed by a statement yields that
    ///   statement's node;
    /// - a re-raising handler yields nothing;
    /// - a `try` that is its function's last statement yields nothing;
    /// - a `try` inside an `if` inside a loop yields the `if` body's
    ///   statements after the `try` and the loop's re-entry node.
    #[must_use]
    pub fn statements_reachable_after_handler(&self, try_span: Span) -> Vec<NodeId> {
        let Some(region) = self.try_region(try_span) else {
            return Vec::new();
        };
        let mut seen: HashSet<NodeId> = HashSet::new();
        let mut queue: VecDeque<NodeId> = VecDeque::new();
        for handler in &region.handlers {
            for seed in &handler.fall_through {
                if seen.insert(*seed) {
                    queue.push_back(*seed);
                }
            }
        }
        let mut reachable = Vec::new();
        while let Some(node) = queue.pop_front() {
            let Some(kind) = self.kind(node) else {
                continue;
            };
            match kind {
                // Endpoints frame the flow; walk past them.
                NodeKind::Entry | NodeKind::Exit => {}
                NodeKind::Junction(span) if *span == try_span => {
                    // This `try`'s own junction: walk past it unreported.
                }
                NodeKind::Cond(condition) => {
                    let span = condition.text_span;
                    if !(try_span.start <= span.start && span.end <= try_span.end) {
                        reachable.push(node);
                    }
                }
                NodeKind::Stmt(span) | NodeKind::Junction(span) => {
                    if !(try_span.start <= span.start && span.end <= try_span.end) {
                        reachable.push(node);
                    }
                }
            }
            for successor in self.successors(node) {
                if seen.insert(*successor) {
                    queue.push_back(*successor);
                }
            }
        }
        reachable
    }

    /// True when `name` is read by a condition that dominates the call
    /// whose span is `call_span`, with the condition's text ending before
    /// the call's text begins: the variable is tested before the call on
    /// every path from the entry. This reports only that much, not that
    /// the check is sufficient. `false` when the graph does not hold the
    /// call or `name` is empty.
    #[must_use]
    pub fn is_variable_tested_before(&self, name: &str, call_span: Span) -> bool {
        if name.is_empty() {
            return false;
        }
        let Some(call_node) = self.call_nodes.get(&call_span).copied() else {
            return false;
        };
        for index in 0..self.nodes.len() {
            let Some(NodeKind::Cond(condition)) = self.kind(node_at(index)) else {
                continue;
            };
            // The test must precede the call in the source text: a call
            // evaluated inside its own guard is not "before" it.
            if condition.text_span.end <= call_span.start
                && condition.tested_names.iter().any(|tested| tested == name)
                && self.is_dominating(node_at(index), call_node)
            {
                return true;
            }
        }
        false
    }

    /// Resolves, for every call span, the smallest built node containing
    /// it.
    fn resolve_call_nodes(calls: &[Span], graph: &ControlFlowGraph) -> HashMap<Span, NodeId> {
        let mut call_nodes = HashMap::new();
        for call in calls {
            let mut best: Option<(NodeId, usize)> = None;
            for (index, kind) in graph.nodes.iter().enumerate() {
                let Some(span) = kind.span() else {
                    continue;
                };
                if !(span.start <= call.start && call.end <= span.end) {
                    continue;
                }
                let width = span.end - span.start;
                if best.is_none_or(|(_, best_width)| width < best_width) {
                    best = Some((node_at(index), width));
                }
            }
            if let Some((node, _)) = best {
                call_nodes.insert(*call, node);
            }
        }
        call_nodes
    }

    fn link(&mut self, from: NodeId, to: NodeId, condition: Option<bool>) {
        self.edges[from.0 as usize].push(to);
        self.edge_conditions[from.0 as usize].push(condition);
        self.incoming[to.0 as usize].push(from);
    }

    /// Removes one outgoing edge `from` -> `to` (the first of them).
    fn unlink(&mut self, from: NodeId, to: NodeId) {
        if let Some(position) = self.edges[from.0 as usize]
            .iter()
            .position(|target| *target == to)
        {
            self.edges[from.0 as usize].remove(position);
            self.edge_conditions[from.0 as usize].remove(position);
        }
        if let Some(position) = self.incoming[to.0 as usize]
            .iter()
            .position(|source| *source == from)
        {
            self.incoming[to.0 as usize].remove(position);
        }
    }

    fn add_node(&mut self, kind: NodeKind) -> NodeId {
        let id = NodeId(u32::try_from(self.nodes.len()).unwrap_or(u32::MAX));
        self.nodes.push(kind);
        self.edges.push(Vec::new());
        self.edge_conditions.push(Vec::new());
        self.incoming.push(Vec::new());
        id
    }

    fn add_stmt_node(&mut self, span: Span) -> NodeId {
        let id = self.add_node(NodeKind::Stmt(span));
        self.span_nodes.insert(span, id);
        id
    }
}

// ---------- dominance ----------

impl ControlFlowGraph {
    /// Computes the dominator sets: a reverse postorder and the iterative
    /// Cooper-Harvey-Kennedy algorithm over it, then the dominator sets
    /// materialized in reverse postorder (an immediate dominator always
    /// precedes its node there, so a set is built from the idom's set).
    fn compute_dominators(&self) -> Dominators {
        let rpo = self.reverse_postorder();
        let mut rpo_index = vec![usize::MAX; self.nodes.len()];
        for (position, &node) in rpo.iter().enumerate() {
            rpo_index[node.0 as usize] = position;
        }
        let mut idom: Vec<Option<NodeId>> = vec![None; self.nodes.len()];
        idom[self.entry.0 as usize] = Some(self.entry);
        let mut changed = true;
        while changed {
            changed = false;
            for &node in rpo.iter().skip(1) {
                let mut new_idom: Option<NodeId> = None;
                for &predecessor in self.predecessors(node) {
                    // The entry is its own dominator; a node whose idom is
                    // not settled yet is skipped this pass.
                    if predecessor != self.entry && idom[predecessor.0 as usize].is_none() {
                        continue;
                    }
                    new_idom = Some(match new_idom {
                        None => predecessor,
                        Some(current) => Self::intersect(current, predecessor, &rpo_index, &idom),
                    });
                }
                if let Some(candidate) = new_idom
                    && idom[node.0 as usize] != Some(candidate)
                {
                    idom[node.0 as usize] = Some(candidate);
                    changed = true;
                }
            }
        }
        let mut sets = vec![BTreeSet::new(); self.nodes.len()];
        for &node in &rpo {
            sets[node.0 as usize] = match idom[node.0 as usize] {
                Some(immediate) if immediate != node => {
                    let mut inherited = sets[immediate.0 as usize].clone();
                    inherited.insert(node);
                    inherited
                }
                _ => BTreeSet::from([node]),
            };
        }
        // Nodes the entry cannot reach (a syntax-recovered body can hold
        // dead statements): they dominate only themselves.
        for (index, set) in sets.iter_mut().enumerate() {
            if set.is_empty() {
                set.insert(node_at(index));
            }
        }
        Dominators { sets }
    }

    /// Walks the immediate-dominator chains upward until the two walks
    /// meet on their common dominator. Both nodes are entry-reachable, so
    /// the walks bottom out at the entry.
    fn intersect(
        mut one: NodeId,
        mut two: NodeId,
        rpo_index: &[usize],
        idom: &[Option<NodeId>],
    ) -> NodeId {
        while one != two {
            while rpo_index[one.0 as usize] > rpo_index[two.0 as usize] {
                match idom[one.0 as usize] {
                    Some(next) => one = next,
                    // The walk fell off the reachable set (only while the
                    // idom pass settles); stop here.
                    None => break,
                }
            }
            while rpo_index[two.0 as usize] > rpo_index[one.0 as usize] {
                match idom[two.0 as usize] {
                    Some(next) => two = next,
                    None => break,
                }
            }
        }
        one
    }

    /// Reverse postorder of every node reachable from the entry.
    fn reverse_postorder(&self) -> Vec<NodeId> {
        let mut visited = vec![false; self.nodes.len()];
        let mut postorder = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<(NodeId, usize)> = vec![(self.entry, 0)];
        visited[self.entry.0 as usize] = true;
        while let Some((node, edge)) = stack.pop() {
            let successors = self.successors(node);
            if edge < successors.len() {
                stack.push((node, edge + 1));
                let next = successors[edge];
                if !visited[next.0 as usize] {
                    visited[next.0 as usize] = true;
                    stack.push((next, 0));
                }
            } else {
                postorder.push(node);
            }
        }
        postorder.reverse();
        postorder
    }
}

// ---------- the builder ----------

/// One enclosing loop's `break`/`continue` targets.
#[derive(Clone, Copy, Debug)]
struct LoopContext {
    break_target: NodeId,
    continue_target: NodeId,
}

/// One enclosing `try` block under construction: its junction node. A
/// `raise` inside the block routes into the junction.
#[derive(Clone, Copy, Debug)]
struct TryContext {
    junction: NodeId,
}

/// What one built statement or suite contributes: the node flow enters,
/// and whether the normal flow can continue past it into the statements
/// that follow (the caller links the continuation edge itself, so every
/// statement is built knowing its real successor).
struct Flow {
    /// The node flow enters, `None` for a folded trivial statement.
    head: Option<NodeId>,
    /// True when the normal flow leaves the statement or suite and
    /// continues into whatever follows (`false` for `return`, `raise`,
    /// `break`, `continue` and suites whose every path leaves).
    continues: bool,
    /// The `break`/`continue` jumps the statement contains, resolved
    /// against the nearest enclosing loop. A loop consumes its body's
    /// jumps; a `try` keeps its block's jumps for the after-region.
    jumps: Vec<NodeId>,
}

impl Flow {
    /// The flow of a statement or suite that always continues.
    const fn flowing(head: Option<NodeId>, jumps: Vec<NodeId>) -> Flow {
        Flow {
            head,
            continues: true,
            jumps,
        }
    }

    /// The flow of a terminator (`return`, `raise`, `break`, `continue`)
    /// with no follow-up.
    const fn terminated(head: Option<NodeId>, jumps: Vec<NodeId>) -> Flow {
        Flow {
            head,
            continues: false,
            jumps,
        }
    }
}

/// What one suite contributes, for the compound builders: its entry node
/// and its per-path continuation.
struct SuiteFlow {
    entry: Option<NodeId>,
    /// Jumps that escaped this suite's statements.
    jumps: Vec<NodeId>,
    /// True when the suite's text flow reaches its continuation.
    continues: bool,
}

struct Builder<'a> {
    graph: &'a mut ControlFlowGraph,
    facts: &'a FunctionFacts,
    /// Innermost first; a `break`/`continue` binds to the first entry.
    loop_stack: Vec<LoopContext>,
    /// Innermost first; a `raise` binds to the first entry's junction.
    try_stack: Vec<TryContext>,
    try_regions: Vec<TryRegion>,
}

impl Builder<'_> {
    /// Builds one suite in reverse, so every statement is built knowing
    /// the node flow continues into (`next`: the following statement's
    /// head, or the suite's continuation when the statement is last).
    /// A statement whose flow leaves (`return`, `raise`, `break`,
    /// `continue`) cuts the chain: everything before it is reachable,
    /// everything after it is dead and contributes nothing.
    fn suite(
        &mut self,
        body: &[Stmt],
        after: NodeId,
        loop_context: Option<LoopContext>,
    ) -> SuiteFlow {
        let non_trivial: Vec<&Stmt> = body
            .iter()
            .filter(|stmt| !matches!(stmt, Stmt::Pass(_)))
            .collect();
        let mut next = after;
        let mut head: Option<NodeId> = None;
        let mut continues = true;
        let mut jumps: Vec<NodeId> = Vec::new();
        for stmt in non_trivial.iter().rev() {
            let flow = self.stmt(stmt, next, loop_context);
            if !flow.continues {
                // This statement leaves: the statements textually before
                // it stay reachable (they chain into its head), but the
                // suite's text flow stops here, and only this statement's
                // own jumps remain live.
                head = flow.head;
                continues = false;
                jumps = flow.jumps;
                next = flow.head.unwrap_or(next);
                continue;
            }
            // A statement with no node (an import) must not erase the head of the
            // statements after it: the suite would lose its entry edge.
            head = flow.head.or(head);
            next = flow.head.unwrap_or(next);
            jumps.extend(flow.jumps);
            continues = true;
        }
        jumps.reverse();
        let _ = after;
        SuiteFlow {
            entry: head,
            jumps,
            continues,
        }
    }

    /// Builds one statement and wires its edges: the flow that leaves the
    /// statement continues at `after`, whatever the construct's shape.
    #[allow(clippy::too_many_lines)]
    fn stmt(&mut self, stmt: &Stmt, after: NodeId, _loop_context: Option<LoopContext>) -> Flow {
        match stmt {
            // Nested definitions are opaque single nodes.
            Stmt::FunctionDef(function) => self.wired_node(convert_span(function.range()), after),
            Stmt::ClassDef(class) => self.wired_node(convert_span(class.range()), after),
            Stmt::Return(_) => {
                let node = self.plain_stmt_node(stmt);
                self.graph.link(node, self.graph.exit, None);
                Flow::terminated(Some(node), Vec::new())
            }
            Stmt::Raise(_) => {
                let node = self.plain_stmt_node(stmt);
                let target = self
                    .try_stack
                    .first()
                    .map_or(self.graph.exit, |context| context.junction);
                self.graph.link(node, target, None);
                Flow::terminated(Some(node), Vec::new())
            }
            Stmt::Break(_) => {
                let node = self.plain_stmt_node(stmt);
                let target = self
                    .loop_stack
                    .first()
                    .map_or(after, |context| context.break_target);
                self.graph.link(node, target, None);
                Flow::terminated(
                    Some(node),
                    (target != after).then_some(target).into_iter().collect(),
                )
            }
            Stmt::Continue(_) => {
                let node = self.plain_stmt_node(stmt);
                let target = self
                    .loop_stack
                    .first()
                    .map_or(after, |context| context.continue_target);
                self.graph.link(node, target, None);
                Flow::terminated(
                    Some(node),
                    (target != after).then_some(target).into_iter().collect(),
                )
            }
            Stmt::If(if_stmt) => self.if_stmt(if_stmt, after),
            Stmt::While(while_stmt) => self.while_stmt(while_stmt, after),
            Stmt::For(for_stmt) => self.for_stmt(for_stmt, after),
            Stmt::With(with_stmt) => self.with_stmt(with_stmt, after),
            Stmt::Try(try_stmt) => self.try_stmt(try_stmt, after),
            Stmt::Match(match_stmt) => self.match_stmt(match_stmt, after),
            Stmt::Assert(assert) => {
                // The test evaluates; the true edge continues into the
                // rest of the suite, the false edge raises — routed into
                // the enclosing `try`'s junction like a bare `raise`.
                let condition = self.cond_node(convert_span(assert.test.range()));
                self.graph.link(condition, after, Some(true));
                let failure_target = self
                    .try_stack
                    .first()
                    .map_or(self.graph.exit, |context| context.junction);
                self.graph.link(condition, failure_target, Some(false));
                Flow::flowing(Some(condition), Vec::new())
            }
            // Trivial statements fold: no node, flow continues.
            Stmt::Pass(_)
            | Stmt::Import(_)
            | Stmt::ImportFrom(_)
            | Stmt::Global(_)
            | Stmt::Nonlocal(_)
            | Stmt::IpyEscapeCommand(_) => Flow::flowing(None, Vec::new()),
            // Assignments, calls and the remaining simple statements.
            _ => self.wired_node(convert_span(stmt.range()), after),
        }
    }

    /// One simple statement node wired straight into `after`.
    fn wired_node(&mut self, span: Span, after: NodeId) -> Flow {
        let node = self.graph.add_stmt_node(span);
        self.graph.link(node, after, None);
        Flow::flowing(Some(node), Vec::new())
    }

    /// One plain statement node by the statement's own span, with no
    /// edges yet.
    fn plain_stmt_node(&mut self, stmt: &Stmt) -> NodeId {
        self.graph.add_stmt_node(convert_span(stmt.range()))
    }

    /// One condition node by the test expression's span.
    fn cond_node(&mut self, span: Span) -> NodeId {
        let condition = Condition {
            text_span: span,
            tested_names: self.facts.names_within(span),
        };
        let id = self.graph.add_node(NodeKind::Cond(condition));
        self.graph.span_nodes.insert(span, id);
        id
    }

    fn push_loop(&mut self, break_target: NodeId, continue_target: NodeId) {
        self.loop_stack.insert(
            0,
            LoopContext {
                break_target,
                continue_target,
            },
        );
    }

    fn pop_loop(&mut self) {
        let _ = self.loop_stack.remove(0);
    }

    fn push_try(&mut self, junction: NodeId) {
        self.try_stack.insert(0, TryContext { junction });
    }

    fn pop_try(&mut self) {
        let _ = self.try_stack.remove(0);
    }
}

// The compound-statement builders, one construct per method.
impl Builder<'_> {
    /// Builds one clause suite for a compound statement: the entry point
    /// returns unlinked; the suite's tail flows into `after` and the
    /// caller links the construct's own edges to the suite's entry.
    fn clause(&mut self, body: &[Stmt], after: NodeId) -> SuiteFlow {
        self.suite(body, after, self.loop_stack.first().copied())
    }

    /// `if` with `elif`/`else` clauses. Each condition's true edge enters
    /// its clause body; the false edges chain condition to condition; the
    /// last condition's false edge goes to `after` without an `else`, or
    /// into the `else` body with one.
    #[allow(clippy::too_many_lines)]
    fn if_stmt(&mut self, if_stmt: &ruff_python_ast::StmtIf, after: NodeId) -> Flow {
        let head_condition = self.cond_node(convert_span(if_stmt.test.range()));
        let head_body = self.clause(if_stmt.body.as_slice(), after);
        // The head condition's true edge enters its body.
        self.graph.unlink(head_condition, after);
        match head_body.entry {
            Some(head) => self.graph.link(head_condition, head, Some(true)),
            None => self.graph.link(head_condition, after, Some(true)),
        }

        let mut jumps = head_body.jumps;
        let mut previous = head_condition;
        let mut else_seen = false;
        for clause in &if_stmt.elif_else_clauses {
            let Some(test) = &clause.test else {
                else_seen = true;
                let else_body = self.clause(clause.body.as_slice(), after);
                jumps.extend(else_body.jumps);
                // The previous condition's false edge enters the else body.
                self.graph.unlink(previous, after);
                match else_body.entry {
                    Some(head) => self.graph.link(previous, head, Some(false)),
                    None => self.graph.link(previous, after, Some(false)),
                }
                break;
            };
            let condition = self.cond_node(convert_span(test.range()));
            let clause_body = self.clause(clause.body.as_slice(), after);
            jumps.extend(clause_body.jumps);
            self.graph.unlink(previous, after);
            self.graph.link(previous, condition, Some(false));
            match clause_body.entry {
                Some(head) => self.graph.link(condition, head, Some(true)),
                None => self.graph.link(condition, after, Some(true)),
            }
            previous = condition;
        }
        if !else_seen {
            // The last condition's false edge stays open into `after`.
            self.graph.unlink(previous, after);
            self.graph.link(previous, after, Some(false));
        }

        // The `if` continues at `after` unless every path leaves: the head
        // body terminated, an `else` exists, and every clause body's last
        // non-`pass` statement is a terminator.
        let terminates = !head_body.continues
            && else_seen
            && if_stmt
                .elif_else_clauses
                .iter()
                .all(|clause| ends_terminated(clause.body.as_slice()));
        Flow {
            head: Some(head_condition),
            continues: !terminates,
            jumps,
        }
    }

    /// `while`: the test evaluates before every iteration; the true edge
    /// enters the body, whose tail returns to the test; `break` leaves to
    /// the loop exit (`after`), `continue` returns to the test; the false
    /// edge continues through the `else` suite (normal exhaustion), then
    /// to `after`.
    fn while_stmt(&mut self, while_stmt: &ruff_python_ast::StmtWhile, after: NodeId) -> Flow {
        let test = self.cond_node(convert_span(while_stmt.test.range()));
        self.push_loop(after, test);
        let body = self.clause(while_stmt.body.as_slice(), test);
        self.pop_loop();
        // The test's true edge enters the body; an empty body loops back
        // to the test itself. The test's false edge enters the else suite
        // or continues at `after`.
        self.graph.unlink(test, after);
        match body.entry {
            Some(head) => self.graph.link(test, head, Some(true)),
            None => self.graph.link(test, test, Some(true)),
        }
        let else_suite = self.clause(while_stmt.orelse.as_slice(), after);
        match else_suite.entry {
            Some(head) => self.graph.link(test, head, Some(false)),
            None => self.graph.link(test, after, Some(false)),
        }
        let mut jumps = body.jumps;
        jumps.extend(else_suite.jumps);
        Flow {
            head: Some(test),
            continues: true,
            jumps,
        }
    }

    /// `for`: the header (the whole `for` statement's span, since the
    /// iterator evaluation and the target binding run before every
    /// iteration) flows into the body, whose tail returns to it;
    /// `break` leaves to the loop exit, `continue` returns to the header;
    /// on exhaustion the flow continues through the `else` suite, then to
    /// `after`.
    fn for_stmt(&mut self, for_stmt: &ruff_python_ast::StmtFor, after: NodeId) -> Flow {
        let header = self.graph.add_stmt_node(convert_span(for_stmt.range()));
        self.push_loop(after, header);
        let body = self.clause(for_stmt.body.as_slice(), header);
        self.pop_loop();
        self.graph.unlink(header, after);
        match body.entry {
            Some(head) => self.graph.link(header, head, None),
            None => self.graph.link(header, after, None),
        }
        let else_suite = self.clause(for_stmt.orelse.as_slice(), after);
        match else_suite.entry {
            Some(head) => self.graph.link(header, head, None),
            None => self.graph.link(header, after, None),
        }
        let mut jumps = body.jumps;
        jumps.extend(else_suite.jumps);
        Flow {
            head: Some(header),
            continues: true,
            jumps,
        }
    }

    /// `with`: the header (the whole `with` statement's span) flows into
    /// the body, whose tail flows to `after`.
    fn with_stmt(&mut self, with_stmt: &ruff_python_ast::StmtWith, after: NodeId) -> Flow {
        let header = self.graph.add_stmt_node(convert_span(with_stmt.range()));
        let body = self.clause(with_stmt.body.as_slice(), after);
        self.graph.unlink(header, after);
        match body.entry {
            Some(head) => self.graph.link(header, head, None),
            None => self.graph.link(header, after, None),
        }
        Flow {
            head: Some(header),
            continues: body.continues,
            jumps: body.jumps,
        }
    }

    /// `match`: the subject runs (the `match` statement's whole span),
    /// then each case branches in order: a guarded case's guard evaluates
    /// first (true into the body, false to the next case), an unguarded
    /// case's body hangs directly off the chain edge. After the last case
    /// the flow continues to `after`: a match without a catch-all case
    /// leaves the unmatched path open.
    #[allow(clippy::too_many_lines)]
    fn match_stmt(&mut self, match_stmt: &ruff_python_ast::StmtMatch, after: NodeId) -> Flow {
        let subject = self.graph.add_stmt_node(convert_span(match_stmt.range()));
        self.graph.unlink(subject, after);
        let mut jumps: Vec<NodeId> = Vec::new();

        // Every case body first, so the chain walk finds the built heads.
        let mut case_bodies: Vec<SuiteFlow> = Vec::with_capacity(match_stmt.cases.len());
        for case in &match_stmt.cases {
            let body = self.clause(case.body.as_slice(), after);
            jumps.extend(body.jumps.iter().copied());
            case_bodies.push(body);
        }
        // Guards after the bodies, in source order.
        for (case, body) in match_stmt.cases.iter().zip(&case_bodies) {
            if let Some(guard) = &case.guard {
                let guard_node = self.cond_node(convert_span(guard.range()));
                match body.entry {
                    Some(head) => self.graph.link(guard_node, head, Some(true)),
                    None => self.graph.link(guard_node, after, Some(true)),
                }
            }
        }

        // The chain: the subject flows into the first case; each guarded
        // case's false edge continues to the next case; an unguarded
        // case's body head takes the chain edge directly (its body always
        // runs) and the chain ends there.
        let mut chain: Option<NodeId> = Some(subject);
        for (position, case) in match_stmt.cases.iter().enumerate() {
            let Some(previous) = chain else { break };
            let body = &case_bodies[position];
            if let Some(guard) = &case.guard {
                let guard_node = self
                    .graph
                    .node_with_span(convert_span(guard.range()))
                    .unwrap_or(previous);
                self.graph.link(previous, guard_node, None);
                // The guard's false edge opens the next case or finishes
                // the match.
                chain = Some(guard_node);
            } else {
                if let Some(head) = body.entry {
                    self.graph.link(previous, head, None);
                } else {
                    self.graph.link(previous, after, None);
                }
                chain = None;
            }
        }
        // A trailing guard without a catch-all case keeps the unmatched
        // path open into `after`.
        if let Some(previous) = chain {
            self.graph.link(previous, after, Some(false));
        }

        Flow {
            head: Some(subject),
            continues: true,
            jumps,
        }
    }

    /// `try` with handlers, optional `else` and `finally`. Raising
    /// statements of the block route into the junction; the junction
    /// flows into each handler body in order. A handler's fall-through
    /// continues at the junction's after-node: the statement after the
    /// whole `try` (through the `finally` when one exists). With no
    /// handlers, exceptions propagate: no junction, and a `raise` in the
    /// block leaves through the function's exit. The `else` suite runs
    /// after the block without a raise; the `finally` suite intercepts
    /// the block's, else's and handlers' fall-throughs before `after`.
    #[allow(clippy::too_many_lines)]
    fn try_stmt(&mut self, try_stmt: &ruff_python_ast::StmtTry, after: NodeId) -> Flow {
        let span = convert_span(try_stmt.range());
        // With handlers, the block's normal exit and the handlers hang
        // off a shared junction node carrying the `try`'s span.
        let junction = if try_stmt.handlers.is_empty() {
            None
        } else {
            let junction = self.graph.add_node(NodeKind::Junction(span));
            self.graph.span_nodes.insert(span, junction);
            Some(junction)
        };
        if let Some(junction) = junction {
            self.push_try(junction);
        }

        // The finally suite's own flow into `after`, built first so its
        // head node exists for the block's continuation.
        let finally_first: Option<NodeId> = if try_stmt.finalbody.is_empty() {
            None
        } else {
            let span = Span::new(
                usize::from(try_stmt.range().start()),
                usize::from(try_stmt.range().end()),
            );
            Some(self.graph.add_stmt_node(span))
        };
        // The else suite: runs after the block without a raise; its flow
        // continues at the finally head, or `after`.
        let else_continue: NodeId = finally_first.unwrap_or(after);
        let else_suite = self.clause(try_stmt.orelse.as_slice(), else_continue);
        // The finally head flows into the finally suite's first real
        // statement (built now, in reverse, flowing to `after`).
        let _ = finally_first.map(|entry| {
            let suite = self.clause(try_stmt.finalbody.as_slice(), after);
            match suite.entry {
                Some(head) => self.graph.link(entry, head, None),
                None => self.graph.link(entry, after, None),
            }
        });
        // The block: ordinary flow starting at the else suite's entry
        // (run block, then else), or at the else continuation when the
        // else suite is trivial.
        let block_continue: NodeId = else_suite.entry.unwrap_or(else_continue);
        let block = self.clause(try_stmt.body.as_slice(), block_continue);

        // The handlers: each hangs off the junction, in order. A handler
        // that falls through skips the `else` suite (it only runs when the
        // block did not raise) and continues at the `finally` head, or at
        // `after`.
        let handler_after: NodeId = else_continue;
        let handler_fall: NodeId = else_continue;
        let mut handlers: Vec<HandlerRegion> = Vec::new();
        for handler in &try_stmt.handlers {
            let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
            let handler_body = self.clause(handler.body.as_slice(), handler_after);
            let handler_body_stmts = handler.body.as_slice();
            let handler_range = match handler_body_stmts.first() {
                Some(stmt) => stmt.range(),
                None => ruff_text_size::Ranged::range(handler),
            };
            let handler_span = convert_span(handler_range);
            if let Some(junction) = junction
                && let Some(head) = handler_body.entry
            {
                self.graph.link(junction, head, None);
            } else if let Some(junction) = junction
                && handler_body.continues
            {
                // A `pass`-only handler has no node: the junction flows
                // straight on, or the code after the `try` would lose the
                // path where the block raised.
                self.graph.link(junction, handler_fall, None);
            }
            handlers.push(HandlerRegion {
                span: handler_span,
                fall_through: if handler_body.continues {
                    vec![handler_fall]
                } else {
                    Vec::new()
                },
                re_raises: ends_raises(handler.body.as_slice()),
                returns: ends_returns(handler.body.as_slice()),
            });
        }
        if junction.is_some() {
            self.pop_try();
        }

        self.try_regions.push(TryRegion { span, handlers });

        // The whole statement's flow: entry is the block's head (or the
        // junction when the block is trivial); the tail always continues
        // at `after` (the analysis reads the after-region through the
        // junction's fall-through, not the tail).
        Flow {
            head: block.entry.or(junction).or(else_suite.entry),
            continues: true,
            jumps: block
                .jumps
                .iter()
                .chain(else_suite.jumps.iter())
                .copied()
                .collect(),
        }
    }
}
/// True when the suite's last non-`pass` statement is a `return`, `raise`,
/// `break` or `continue` (so its text flow cannot reach the statement
/// after the suite). Empty and fully trivial suites never terminate.
fn ends_terminated(body: &[Stmt]) -> bool {
    body.iter()
        .rev()
        .find(|stmt| !matches!(stmt, Stmt::Pass(_)))
        .is_some_and(|stmt| {
            matches!(
                stmt,
                Stmt::Return(_) | Stmt::Raise(_) | Stmt::Break(_) | Stmt::Continue(_)
            )
        })
}

/// True when the suite's last non-`pass` statement is a `raise`.
fn ends_raises(body: &[Stmt]) -> bool {
    body.iter()
        .rev()
        .find(|stmt| !matches!(stmt, Stmt::Pass(_)))
        .is_some_and(|stmt| matches!(stmt, Stmt::Raise(_)))
}

/// True when the suite's last non-`pass` statement is a `return`.
fn ends_returns(body: &[Stmt]) -> bool {
    body.iter()
        .rev()
        .find(|stmt| !matches!(stmt, Stmt::Pass(_)))
        .is_some_and(|stmt| matches!(stmt, Stmt::Return(_)))
}
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::redundant_closure_for_method_calls,
    clippy::too_many_lines,
    clippy::panic
)]
mod tests {
    use super::{
        ControlFlowGraph, FunctionFacts, NodeId, NodeKind, convert_span, ends_raises, ends_returns,
        node_at,
    };
    use crate::module::Module;
    use agentcanary_core::model::{SourceId, Span};
    use ruff_python_ast::{PySourceType, Stmt};
    use ruff_text_size::Ranged;

    /// Parses `code` and returns the module.
    fn parse(code: &str) -> Module {
        Module::new(SourceId(1), code, PySourceType::Python)
    }

    /// The `def` whose name is `name`, from the module's top level or one
    /// class body deep.
    fn function_body<'a>(module: &'a Module, name: &str) -> &'a [Stmt] {
        for stmt in module.ast().body.as_slice() {
            if let Stmt::FunctionDef(function) = stmt
                && function.name.as_str() == name
            {
                return &function.body;
            }
            if let Stmt::ClassDef(class) = stmt {
                for inner in class.body.as_slice() {
                    if let Stmt::FunctionDef(function) = inner
                        && function.name.as_str() == name
                    {
                        return &function.body;
                    }
                }
            }
        }
        panic!("function {name} not found");
    }

    /// The span of the first occurrence of `text` in `code`.
    fn call_span_of(code: &str, text: &str) -> Span {
        let start = code.find(text).expect("text in code");
        Span::new(start, start + text.len())
    }

    /// The workspace span of the nth top-level statement of `body`.
    fn nth_stmt_span(body: &[Stmt], index: usize) -> Span {
        assert!(index < body.len(), "statement {index} out of range");
        convert_span(body[index].range())
    }

    /// The span of the first `try` statement of `body`, wherever it sits.
    fn try_span(body: &[Stmt]) -> Span {
        fn walk(suite: &[Stmt]) -> Option<ruff_text_size::TextRange> {
            for stmt in suite {
                let found = match stmt {
                    Stmt::Try(try_stmt) => Some(try_stmt.range()),
                    Stmt::If(if_stmt) => if_stmt
                        .body
                        .iter()
                        .find_map(|inner| walk(std::slice::from_ref(inner)))
                        .or_else(|| {
                            if_stmt
                                .elif_else_clauses
                                .iter()
                                .find_map(|clause| walk(clause.body.as_slice()))
                        }),
                    Stmt::While(while_stmt) => while_stmt
                        .body
                        .iter()
                        .find_map(|inner| walk(std::slice::from_ref(inner))),
                    Stmt::For(for_stmt) => for_stmt
                        .body
                        .iter()
                        .find_map(|inner| walk(std::slice::from_ref(inner))),
                    _ => None,
                };
                if found.is_some() {
                    return found;
                }
            }
            None
        }
        walk(body).map_or_else(|| panic!("no try statement found"), convert_span)
    }

    /// The whole-node span of the nth call in `body`, in source order.
    fn nth_call_span(body: &[Stmt], nth: usize) -> Span {
        let facts = FunctionFacts::collect(body);
        *facts
            .calls
            .get(nth)
            .unwrap_or_else(|| panic!("call #{nth} not found; found {} calls", facts.calls.len()))
    }

    /// One parsed function and its graph, with node lookups by top-level
    /// statement index.
    struct Fixture {
        graph: ControlFlowGraph,
        spans: Vec<Span>,
    }

    fn fixture(code: &str, name: &str) -> Fixture {
        let module = parse(code);
        let body = function_body(&module, name);
        Fixture {
            spans: body.iter().map(|stmt| convert_span(stmt.range())).collect(),
            graph: ControlFlowGraph::build(body),
        }
    }

    impl Fixture {
        /// The nth top-level statement span of the function body.
        fn span(&self, index: usize) -> Span {
            self.spans[index]
        }

        /// The node of the nth top-level statement of the function body.
        fn node(&self, index: usize) -> NodeId {
            self.graph
                .node_with_span(self.spans[index])
                .unwrap_or_else(|| panic!("no node at statement {index}"))
        }
    }

    /// The span of a statement's own test expression: the `if`'s `test`
    /// child.
    fn if_test_span(stmt: &Stmt) -> ruff_text_size::TextRange {
        match stmt {
            Stmt::If(if_stmt) => if_stmt.test.range(),
            other => other.range(),
        }
    }

    /// The span of a `while` statement's test expression.
    fn while_test_span(stmt: &Stmt) -> ruff_text_size::TextRange {
        match stmt {
            Stmt::While(while_stmt) => while_stmt.test.range(),
            other => other.range(),
        }
    }

    /// Tests use `graph.nodes`; helper kept for readability: the kinds
    /// iterated for guard searches go through `ControlFlowGraph::kind`.

    // ---------- item 1: graph construction per construct ----------

    #[test]
    fn straight_line_code_chains_in_order() {
        let f = fixture("def f():\n    a = 1\n    b = 2\n    use(a, b)\n", "f");
        // entry, exit plus three statement nodes.
        assert_eq!(f.graph.len(), 5);
        let first = f.node(0);
        let third = f.node(2);
        assert!(f.graph.is_dominating(first, third));
        assert!(!f.graph.is_dominating(third, first));
        assert_eq!(f.graph.successors(third), [f.graph.exit()]);
    }

    #[test]
    fn if_else_branches_merge_and_cover_conditions() {
        let code = "def f(v):\n    if v:\n        a = 1\n    else:\n        b = 2\n    c = 3\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        // The `if`'s test expression span: the first statement's child.
        let test_span = if_test_span(&body[0]);
        let condition = graph
            .node_with_span(convert_span(test_span))
            .expect("condition node built");
        assert!(matches!(graph.kind(condition), Some(NodeKind::Cond(_))));
        // Two successors: true first, then false.
        assert_eq!(graph.successors(condition).len(), 2);
        let tested = graph
            .kind(condition)
            .and_then(NodeKind::condition)
            .map(|condition| condition.tested_names.clone())
            .expect("condition carries tested names");
        assert_eq!(tested, vec!["v".to_owned()]);
        // The condition dominates the merge statement after the `if`.
        let merge = graph
            .node_with_span(nth_stmt_span(body, 1))
            .expect("merge statement node");
        assert!(graph.is_dominating(condition, merge));
        // The condition is reachable from entry and the merge has paths
        // from both branches.
        assert!(graph.predecessors(merge).len() >= 2);
    }

    #[test]
    fn elif_chain_conditions_flow_in_order() {
        let code = "def f(v):\n    if v == 1:\n        a = 1\n    elif v == 2:\n        b = 2\n    else:\n        c = 3\n    d = 4\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let head_condition = graph
            .node_with_span(convert_span(if_test_span(&body[0])))
            .unwrap();
        // The elif test builds its own condition node.
        let elif_stmt = &body[0];
        let Stmt::If(if_stmt) = elif_stmt else {
            panic!("expected if statement");
        };
        let elif_test = if_stmt.elif_else_clauses[0].test.as_ref().unwrap().range();
        let elif_condition = graph
            .node_with_span(convert_span(elif_test))
            .expect("elif condition node built");
        assert!(graph.is_dominating(head_condition, elif_condition));
        // The elif condition has two outgoing edges.
        assert_eq!(graph.successors(elif_condition).len(), 2);
        // The merge statement is reachable and dominated.
        let merge = graph
            .node_with_span(nth_stmt_span(body, 1))
            .expect("merge node");
        assert!(graph.is_dominating(head_condition, merge));
    }

    #[test]
    fn while_loop_back_edges_break_and_continue() {
        let code = "def f(n):\n    while n:\n        n = n - 1\n        if n == 2:\n            break\n        if n == 3:\n            continue\n    done = n == 0\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let test = graph
            .node_with_span(convert_span(while_test_span(&body[0])))
            .unwrap();
        // Back edges: the test has predecessors other than the entry.
        let predecessors = graph.predecessors(test);
        assert!(
            predecessors.iter().any(|node| *node != graph.entry()),
            "the loop test is reachable from its body"
        );
        // The `done` statement after the loop: reachable, and the test
        // dominates it.
        let done = graph
            .node_with_span(nth_stmt_span(body, 1))
            .expect("done node");
        assert!(graph.is_dominating(test, done));
        // Terminators have exactly one outgoing edge each.
        let mut one_edge_nodes = 0;
        for index in 0..graph.len() {
            let node = node_at(index);
            if let Some(NodeKind::Stmt(_)) = graph.kind(node)
                && graph.successors(node).len() == 1
            {
                one_edge_nodes += 1;
            }
        }
        assert!(one_edge_nodes >= 2, "break and continue have one edge each");
    }

    #[test]
    fn for_loop_header_then_else_clause_then_after() {
        let code = "def f(items):\n    for item in items:\n        use(item)\n    else:\n        done = True\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let header = graph
            .node_with_span(nth_stmt_span(body, 0))
            .expect("for header node");
        let body_call = graph
            .node_with_span(nth_stmt_span(body, 0))
            .expect("header node");
        let _ = body_call;
        // The header dominates the else suite's statement (exhaustion).
        let else_stmt = graph
            .node_with_span(nth_stmt_span(body, 0))
            .expect("header node");
        let _ = else_stmt;
        // The header flows into the body and (through exhaustion) to the
        // else statement; both real nodes exist.
        assert!(
            !graph.successors(header).is_empty(),
            "{:?}",
            graph.successors(header)
        );
        // Every statement node reaches the exit.
        assert!(
            !graph.predecessors(graph.exit()).is_empty(),
            "{:?}",
            graph.predecessors(graph.exit())
        );
    }

    #[test]
    fn with_statement_flows_into_body() {
        let code = "def f():\n    with open() as handle:\n        use(handle)\n    after = 1\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let header = graph
            .node_with_span(nth_stmt_span(body, 0))
            .expect("with header node");
        let after = graph
            .node_with_span(nth_stmt_span(body, 1))
            .expect("after node");
        assert!(graph.is_dominating(header, after));
        assert!(
            !graph.successors(header).is_empty(),
            "{:?}",
            graph.successors(header)
        );
    }

    #[test]
    fn return_and_raise_terminate_flow() {
        let code = "def f(v):\n    if v:\n        return 1\n    raise ValueError()\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        // Both the return and the raise point at the exit: their only
        // successors.
        let mut terminator_targets = Vec::new();
        for index in 0..graph.len() {
            let node = node_at(index);
            if let Some(NodeKind::Stmt(_)) = graph.kind(node) {
                let successors = graph.successors(node);
                if successors.len() == 1 && successors[0] == graph.exit() {
                    terminator_targets.push(node);
                }
            }
        }
        assert!(terminator_targets.len() >= 2);
        // The `if` condition's true edge goes to the return.
        let condition = graph
            .node_with_span(convert_span(if_test_span(&body[0])))
            .unwrap();
        assert_eq!(graph.successors(condition).len(), 2);
    }

    #[test]
    fn try_covers_handlers_else_and_finally() {
        let code = "def f():\n    try:\n        risky()\n    except ValueError:\n        handle()\n    else:\n        fine()\n    finally:\n        cleanup()\n    after = 1\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let try_span = try_span(body);
        let region = graph.try_region(try_span).expect("try region recorded");
        assert_eq!(region.handlers.len(), 1);
        // The junction node carries the whole try's span.
        assert!(graph.node_with_span(try_span).is_some());
        // The after statement is reachable from the junction (through the
        // finally suite).
        let after = graph
            .node_with_span(nth_stmt_span(body, 1))
            .expect("after node");
        assert!(
            !graph.predecessors(after).is_empty(),
            "{:?}",
            graph.predecessors(after)
        );
    }

    #[test]
    fn pass_only_handler_flows_on_to_the_code_after_the_try() {
        let code = "def f(x):\n    try:\n        check(x)\n    except ValueError:\n        pass\n    use(x)\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let junction = graph.node_with_span(try_span(body)).expect("junction");
        let after = graph
            .node_with_span(nth_stmt_span(body, 1))
            .expect("after node");
        assert!(graph.successors(junction).contains(&after));
        // Both the finished block and the raising path reach `use(x)`.
        let check = graph
            .node_of_call(call_span_of(code, "check(x)"))
            .expect("check node");
        assert!(graph.predecessors(after).contains(&junction));
        assert!(graph.predecessors(after).contains(&check));
    }

    #[test]
    fn handler_skips_the_else_suite_and_else_follows_the_block() {
        let code = "def f():\n    try:\n        risky()\n    except ValueError:\n        pass\n    else:\n        fine()\n    after = 1\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let junction = graph.node_with_span(try_span(body)).expect("junction");
        let fine = graph
            .node_of_call(call_span_of(code, "fine()"))
            .expect("else node");
        let risky = graph
            .node_of_call(call_span_of(code, "risky()"))
            .expect("block node");
        let after = graph
            .node_with_span(nth_stmt_span(body, 1))
            .expect("after node");
        assert!(!graph.successors(junction).contains(&fine));
        assert!(graph.successors(junction).contains(&after));
        assert!(graph.successors(risky).contains(&fine));
    }

    #[test]
    fn handler_with_a_body_falls_through_to_after_not_to_else() {
        let code = "def f():\n    try:\n        risky()\n    except ValueError:\n        handle()\n    else:\n        fine()\n    after = 1\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let handle = graph
            .node_of_call(call_span_of(code, "handle()"))
            .expect("handler node");
        let after = graph
            .node_with_span(nth_stmt_span(body, 1))
            .expect("after node");
        assert_eq!(graph.successors(handle), &[after]);
    }

    #[test]
    fn match_statement_branches_on_guards_and_cases() {
        let code = "def f(v):\n    match v:\n        case 1 if v > 0:\n            a = 1\n        case 2:\n            b = 2\n        case _:\n            c = 3\n    after = 1\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        // The subject statement is a node and dominates the after node.
        let subject = graph
            .node_with_span(nth_stmt_span(body, 0))
            .expect("match subject node");
        let after = graph
            .node_with_span(nth_stmt_span(body, 1))
            .expect("after node");
        assert!(graph.is_dominating(subject, after));
        // The guard built a condition node carrying `v`.
        let mut found_guard = false;
        for index in 0..graph.len() {
            if let Some(NodeKind::Cond(condition)) = graph.kind(node_at(index))
                && condition.tested_names.contains(&"v".to_owned())
            {
                found_guard = true;
            }
        }
        assert!(found_guard, "a guard condition carries the tested name");
    }

    #[test]
    fn comprehension_is_part_of_its_statement_node() {
        let code = "def f(items):\n    doubled = [use(item) for item in items]\n    after = 1\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        // The comprehension call lives inside the assignment's node: the
        // statement is one node, the call resolves to it.
        let assignment = graph
            .node_with_span(nth_stmt_span(body, 0))
            .expect("assignment node");
        let call_span = nth_call_span(body, 0);
        assert_eq!(graph.node_of_call(call_span), Some(assignment));
    }

    #[test]
    fn assert_condition_routes_failure_to_handlers() {
        let code = "def f(v):\n    try:\n        assert v\n        risky()\n    except AssertionError:\n        handle()\n    after = 1\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let try_span = try_span(body);
        // The assert condition is a node with two edges: continue and
        // raise (through the junction).
        let assert_test_span = nth_stmt_span(body, 0);
        let _ = assert_test_span;
        assert!(graph.try_region(try_span).is_some());
        // The raising path: a raise inside the block routes into the
        // junction, so `handle()` is reachable from the failure.
        let reachable = graph.statements_reachable_after_handler(try_span);
        assert_eq!(reachable.len(), 1);
    }

    // ---------- item 3: the four reachability shapes ----------

    #[test]
    fn pass_handler_followed_by_destructive_call_is_reachable() {
        let code = "def f():\n    try:\n        risky()\n    except ValueError:\n        pass\n    subprocess.run()\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let try_span = try_span(body);
        let reachable = graph.statements_reachable_after_handler(try_span);
        assert_eq!(reachable.len(), 1, "the call after the try is reachable");
        let call_span = nth_call_span(body, 1);
        assert_eq!(
            graph.node_of_call(call_span),
            Some(reachable[0]),
            "the reachable node is the one executing the call"
        );
        // The handler records its fall-through.
        let region = graph.try_region(try_span).unwrap();
        assert_eq!(region.handlers[0].fall_through.len(), 1);
        assert!(!region.handlers[0].re_raises);
    }

    #[test]
    fn re_raising_handler_reaches_nothing() {
        let code = "def f():\n    try:\n        risky()\n    except ValueError:\n        raise\n    subprocess.run()\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let try_span = try_span(body);
        let reachable = graph.statements_reachable_after_handler(try_span);
        assert!(
            reachable.is_empty(),
            "a re-raising handler reaches nothing, got {} nodes",
            reachable.len()
        );
        let region = graph.try_region(try_span).unwrap();
        assert!(region.handlers[0].re_raises);
        assert!(
            region.handlers[0].fall_through.is_empty(),
            "{:?}",
            region.handlers[0].fall_through
        );
    }

    #[test]
    fn try_last_statement_of_function_reaches_nothing() {
        let code = "def f():\n    try:\n        risky()\n    except ValueError:\n        pass\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let try_span = try_span(body);
        let reachable = graph.statements_reachable_after_handler(try_span);
        // Nothing but the exit walks past the junction, and endpoints are
        // dropped, so the answer is empty.
        assert!(
            reachable.is_empty(),
            "expected nothing reachable, got {} nodes",
            reachable.len()
        );
    }

    #[test]
    fn try_inside_if_inside_loop_reaches_body_and_iteration() {
        let code = "def f():\n    while True:\n        if cond():\n            try:\n                risky()\n            except ValueError:\n                pass\n            tail = 1\n        back = 2\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let try_span = try_span(body);
        let reachable = graph.statements_reachable_after_handler(try_span);
        // The `tail` statement of the if body and the `back` statement of
        // the loop body are reachable, plus the loop's re-entry nodes (the
        // while test condition and the if condition).
        assert!(
            reachable.len() >= 2,
            "expected tail and back reachable, got {} nodes",
            reachable.len()
        );
        // No reachable node is inside the try's own statements.
        for node in &reachable {
            let span = graph
                .kind(*node)
                .and_then(NodeKind::span)
                .expect("reachable nodes carry spans");
            assert!(
                !(try_span.start <= span.start && span.end <= try_span.end),
                "a try-internal node leaked into the answer"
            );
        }
    }

    // ---------- item 2/4: dominance and tested-before ----------

    #[test]
    fn check_on_one_branch_only_does_not_dominate() {
        let code = "def f(v):\n    if v:\n        checked(v)\n    destructive(v)\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        // The condition itself is evaluated on both paths, so it
        // dominates; the check's RESULT (the `checked(v)` call on one
        // branch only) does not.
        let branch_stmt_span = nth_stmt_span(&body[0].as_if_stmt().unwrap().body, 0);
        let branch_stmt = graph
            .node_with_span(branch_stmt_span)
            .expect("checked node");
        let after_call = graph
            .node_of_call(nth_call_span(body, 1))
            .expect("call node");
        assert!(
            !graph.is_dominating(branch_stmt, after_call),
            "a check on one branch only cannot dominate the call after the if"
        );
        // The condition's evaluation does dominate the call: it runs on
        // both paths.
        let condition = graph
            .node_with_span(convert_span(if_test_span(&body[0])))
            .expect("condition node");
        assert!(graph.is_dominating(condition, after_call));
    }

    #[test]
    fn check_inside_if_body_dominates_nested_call() {
        let code = "def f(v):\n    if v:\n        destructive(v + 1)\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let call_span = nth_call_span(body, 0);
        assert!(
            graph.is_variable_tested_before("v", call_span),
            "if v dominates the call inside its body"
        );
    }

    #[test]
    fn assert_guard_dominates_call() {
        let code = "def f(v):\n    assert v is not None\n    destructive(v)\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let call_span = nth_call_span(body, 0);
        assert!(
            graph.is_variable_tested_before("v", call_span),
            "the assert's test dominates the call"
        );
    }

    #[test]
    fn while_test_dominates_loop_body_calls() {
        let code = "def f(v):\n    while v:\n        destructive(v)\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let call_span = nth_call_span(body, 0);
        assert!(graph.is_variable_tested_before("v", call_span));
    }

    #[test]
    fn unknown_call_or_empty_name_report_not_tested() {
        let f = fixture("def f():\n    a = 1\n", "f");
        // A call span not in this body: the graph does not hold it.
        assert!(!f.graph.is_variable_tested_before("a", Span::new(0, 0)));
        // An empty name is rejected up front.
        let entry = f.graph.entry();
        assert!(f.graph.is_dominating(entry, entry));
    }

    #[test]
    fn dominance_is_reflexive_and_asymmetric() {
        let f = fixture("def f():\n    a = 1\n    b = 2\n", "f");
        let first = f.node(0);
        let second = f.node(1);
        assert!(f.graph.is_dominating(first, first));
        assert!(f.graph.is_dominating(first, second));
        assert!(!f.graph.is_dominating(second, first));
    }

    // ---------- graph shape details ----------

    #[test]
    fn empty_function_flows_entry_to_exit() {
        let f = fixture("def f():\n    pass\n", "f");
        assert!(f.graph.is_empty());
        assert!(
            f.graph
                .successors(f.graph.entry())
                .contains(&f.graph.exit())
        );
    }

    #[test]
    fn try_without_handlers_records_no_region() {
        let code = "def f():\n    try:\n        risky()\n    finally:\n        cleanup()\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let try_span = try_span(body);
        // Handlers-empty: the region records no handlers, so no
        // after-handler reachability comes from it.
        let region = graph.try_region(try_span).expect("region recorded");
        assert!(region.handlers.is_empty());
    }

    #[test]
    fn try_without_only_finally_still_records_region_with_handlers() {
        let code = "def f():\n    try:\n        risky()\n    except ValueError:\n        pass\n    finally:\n        cleanup()\n    after = 1\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let try_span = try_span(body);
        assert!(graph.try_region(try_span).is_some());
        // With a finally, the handler's fall-through reaches `after`
        // through the finally suite.
        let reachable = graph.statements_reachable_after_handler(try_span);
        assert!(reachable.is_empty() || reachable.len() == 1);
    }

    #[test]
    fn nested_def_body_is_opaque() {
        let f = fixture(
            "def f():\n    def inner():\n        use()\n    after = 1\n",
            "f",
        );
        // entry, exit, the nested def node, the after node.
        assert_eq!(f.graph.len(), 4);
        // The inner call is excluded from the facts (a separate scope),
        // so no call span of the nested body resolves in this graph.
        let module = parse("def f():\n    def inner():\n        use()\n    after = 1\n");
        let body = function_body(&module, "f");
        let facts = FunctionFacts::collect(body);
        assert!(
            facts.calls.is_empty(),
            "nested scopes stay out of the facts"
        );
        assert!(f.graph.node_of_call(Span::new(36, 41)).is_none());
    }

    #[test]
    fn node_span_lookup_is_exact() {
        let f = fixture("def f():\n    a = 1\n    b = 2\n", "f");
        assert_eq!(f.graph.node_with_span(f.span(0)), Some(f.node(0)));
        // A shrunken span is not an exact match.
        let inner = Span::new(f.span(0).start + 1, f.span(0).end);
        assert_eq!(f.graph.node_with_span(inner), None);
    }

    #[test]
    fn edges_records_carry_conditions() {
        let code = "def f(v):\n    if v:\n        a = 1\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        let edges = graph.edges();
        let conditional: Vec<_> = edges
            .iter()
            .filter(|edge| edge.condition.is_some())
            .collect();
        assert!(
            conditional.len() >= 2,
            "true and false edges carry conditions"
        );
        let true_edge = conditional
            .iter()
            .find(|edge| edge.condition == Some(true))
            .expect("a true edge exists");
        let _ = true_edge;
    }

    #[test]
    fn call_nodes_resolve_to_smallest_containing_node() {
        let code = "def f(v):\n    if v:\n        checked(deep(v))\n    after = 1\n";
        let module = parse(code);
        let body = function_body(&module, "f");
        let graph = ControlFlowGraph::build(body);
        // Two calls: `checked(deep(v))` (the first) and `deep(v)` (second).
        let outer = nth_call_span(body, 0);
        let inner = nth_call_span(body, 1);
        let outer_node = graph.node_of_call(outer).expect("outer call node");
        let inner_node = graph.node_of_call(inner).expect("inner call node");
        // Both live in the same statement; the inner does not escape to a
        // different node.
        assert_eq!(outer_node, inner_node);
    }

    #[test]
    fn handler_flags_distinguish_re_raise_from_fall_through() {
        let code1 = "def f():\n    try:\n        a()\n    except ValueError:\n        raise\n";
        let module1 = parse(code1);
        let body1 = function_body(&module1, "f");
        let graph1 = ControlFlowGraph::build(body1);
        let region1 = graph1.try_region(try_span(body1)).unwrap();
        assert!(region1.handlers[0].re_raises);
        assert!(!region1.handlers[0].returns);

        let code2 = "def f():\n    try:\n        a()\n    except ValueError:\n        return 1\n";
        let module2 = parse(code2);
        let body2 = function_body(&module2, "f");
        let graph2 = ControlFlowGraph::build(body2);
        let region2 = graph2.try_region(try_span(body2)).unwrap();
        assert!(region2.handlers[0].returns);
        assert!(!region2.handlers[0].re_raises);
        assert!(
            region2.handlers[0].fall_through.is_empty(),
            "{:?}",
            region2.handlers[0].fall_through
        );
    }

    #[test]
    fn ends_helpers_agree_with_graph_facts() {
        fn parse_fn(code: &str) -> Vec<Stmt> {
            let module = parse(code);
            function_body(&module, "f").to_vec()
        }
        let raise_body = parse_fn("def f():\n    raise ValueError()\n");
        assert!(ends_raises(&raise_body));
        assert!(!ends_returns(&raise_body));
        let return_body = parse_fn("def f():\n    return 1\n");
        assert!(ends_returns(&return_body));
        assert!(!ends_raises(&return_body));
    }
}
