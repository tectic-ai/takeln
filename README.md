<h1>
  <picture>
    <source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/tectic-ai/takeln/main/docs/media/takeln-compact.svg">
    <img alt="takeln: Agent runs that survive a crash and wait for a human. Part of the tectic suite." width="100%" src="docs/media/takeln-social.svg">
  </picture>
</h1>

takeln is a Rust library that runs an agent as a graph of steps, saves a checkpoint after each one, and picks up from the last checkpoint after a crash or a human decision.

One of three parts of the **tectic suite**: **takeln runs** + [Reede](https://github.com/tectic-ai/reede) proves + [weeger](https://github.com/tectic-ai/weeger) learns.

<img align="right" width="420" src="docs/media/quickstart.svg" alt="Terminal replay: a run is killed in its second step, and the next process resumes there">

## Quick start

You need [Rust 1.89 or newer](https://rustup.rs) and a C compiler for the bundled SQLite. No API key, no server.

**1. Get the code.**

```sh
git clone https://github.com/tectic-ai/takeln
cd takeln
```

**2. Start a run that dies.** It finishes `fetch`, then the process aborts inside `summarise`. The error is the point.

```sh
cargo run --features sqlite --example survive_crash
```

**3. Run the same command again.** Expect `checkpoint found, resuming`, no second `fetch`, and `done: fetch -> summarise -> publish`.

```sh
cargo run --features sqlite --example survive_crash
```

A step that was cut off runs again from its start, so give outside effects an idempotency key: `NodeContext::execution_id` stays the same across a resume.

To see a run stop for a person's approval, try `cargo run --example hitl_approval`.

## One suite, three parts

| Part | Its job | What you get |
|---|---|---|
| **takeln** (this repository) | **Runs** the agent | durable steps, crash recovery, approval gates, budgets |
| [Reede](https://github.com/tectic-ai/reede) | **Governs** it and **proves** what it did | spending limits, allowed hosts, expiring credentials, signed receipts |
| [weeger](https://github.com/tectic-ai/weeger) | **Learns** from the people who correct it | edits as evidence, proposed lessons, replay checks, human approval |

A run goes through them in that order: takeln pauses it for a person, Reede refuses it or signs a receipt for it, and weeger ties the person's correction to that same receipt. [One runnable example](https://github.com/tectic-ai/weeger/blob/main/examples/suite.rs) shows all three on a single reply.

Use one part or all of them. takeln and Reede do not depend on each other. weeger is the feedback part of the Reede crate under its own name, so installing weeger installs Reede. All three are Rust and Apache-2.0. The names are Plattdeutsch, because the suite is built in Hamburg.

## Use it in your project

```sh
cargo add takeln async-trait
cargo add serde --features derive
cargo add tokio --features macros,rt-multi-thread
```

```rust
use async_trait::async_trait;
use takeln::{Graph, Node, NodeContext, NodeOutput, GraphError, InMemoryCheckpointer};

#[derive(Clone, serde::Serialize, serde::Deserialize, Default)]
struct MyState { value: String }

struct AppendNode { suffix: String }

#[async_trait]
impl Node<MyState> for AppendNode {
    async fn call(&self, _ctx: NodeContext, mut state: MyState) -> Result<NodeOutput<MyState>, GraphError> {
        state.value.push_str(&self.suffix);
        Ok(NodeOutput::bare(state))
    }
}

#[tokio::main]
async fn main() {
    let mut graph = Graph::new();
    graph.add_node("A", AppendNode { suffix: "A".to_string() });
    graph.add_node("B", AppendNode { suffix: "B".to_string() });
    graph.add_edge("A", "B");
    graph.add_edge("B", "__END__");

    let checkpointer = InMemoryCheckpointer::new();
    let state = graph.run("thread_1", MyState::default(), "A", &checkpointer, None).await.unwrap();
    println!("Final State Value: {}", state.value); // Prints "AB"
}
```

Add `--features sqlite` or `--features postgres` to `cargo add takeln` for checkpoints that outlive the process. The in-memory store does not.

## Is it for you?

- **Yes**, if you write Rust and want durable agent runs inside your own binary, with no extra service to operate.
- **Look at [LangGraph](https://docs.langchain.com/oss/python/langgraph/overview)** if your agent is in Python.
- **Look at [Temporal](https://docs.temporal.io) or [Restate](https://docs.restate.dev)** if you want a separate workflow server shared by services in several languages.

## Core Concepts

### 1. Nodes
A `Node` represents a single computational task or agent invocation. It implements the `Node<S>` trait, taking a generic `State` type and returning a modified state wrapped with execution metadata.

### 2. Edges & Transitions
Edges represent transitions between nodes. They can be:
- **Unconditional**: A static transition from Node A to Node B.
- **Conditional**: A transition determined by a function matching on the current graph state.
- **Event-driven**: ADK-style routing where the node itself returns a specific transition event.

### 3. Checkpointer
A `Checkpointer` saves and restores execution states with rich metadata. Each checkpoint records its `CheckpointStatus` (`Complete`, `Running`, `Yielded`, `Failed`, `Interrupted`) and returns a `CheckpointMeta` on load. In-memory, SQLite, and PostgreSQL checkpointers are provided out-of-the-box.

### 4. First-Class Resumption
Resuming a failed or yielding workflow is extremely ergonomic. Instead of manually parsing the loaded checkpoint, you can call `resume` (for sequential flows) or `resume_dag` (for parallel DAG execution). These APIs automatically align the node statuses, apply crash recovery policies, and run the remaining workflow to completion:
```rust
// Resume sequential run automatically
let final_state = graph.resume("thread_1", &checkpointer, None).await.unwrap();

// Resume wave-based parallel DAG execution
let final_state = graph.resume_dag("thread_1", &mut dag, &checkpointer, None, 10).await.unwrap();
```

### 5. Crash Recovery
When a process crashes mid-execution, the last checkpoint may have `Running` status. `CrashRecoveryPolicy` controls what happens on resume:
- **`ResetToPending`** (default): Re-execute the interrupted node.
- **`FailFast`**: Return an error immediately.
- **`SkipAndContinue`**: Skip the interrupted node and continue.

### 6. Per-Node Execution Policies
Override graph-level settings on individual nodes using `NodeConfig`:
```rust
graph.add_node_with_config("expensive_llm", my_node, NodeConfig {
    retry_policy: Some(RetryPolicy { max_attempts: 5, ..Default::default() }),
    timeout: Some(Duration::from_secs(30)),
    budget_eur: Some(0.50),
});
```

### 7. Wave Failure Modes
Control how parallel DAG waves handle failures:
- **`FailFast`** (default): Abort the entire graph on the first node failure.
- **`ContinueOnError`**: Complete all remaining nodes, then return `TakelnError::PartialWaveFailure` with both succeeded and failed node lists.

### 8. Observability
Built-in support for structured tracing and custom metrics:

- **`TracingEmitter`** - plug-and-play emitter that logs structured spans via the `tracing` crate.
- **`MetricsHook`** - trait for integrating with Prometheus, StatsD, OpenTelemetry Metrics, etc. Callbacks fire on node completion, graph completion, and checkpoint saves.
- **`ExecutionRecord`** - timestamped execution history accessible via `graph.execution_history()` for replay and auditing.

```rust
// Use TracingEmitter for structured logging
let graph = Graph::<MyState>::with_emitter(Arc::new(TracingEmitter));

// Or add a custom metrics hook
graph.set_metrics_hook(my_prometheus_hook);

// After execution, inspect history
let records = graph.execution_history().await;
```

### 9. Typed Errors
`takeln` enforces typed error handling. Node executions return a `GraphError` representing workflow signals (e.g. `Yield`, `Retryable`, `Fatal`), while the runner returns a `TakelnError` (e.g., `NodeNotFound`, `BudgetExceeded`, `CheckpointError`, `PartialWaveFailure`, `StepLimitExceeded`), making it easy to programmatically decide whether to retry or escalate.

### 10. Sequential Loops
Conditional edges can create cycles in `Graph::run()`, enabling retry loops and iterative refinement patterns. The `max_sequential_steps` resource limit (default: 1,000) prevents infinite loops.

### 11. Structured Human-in-the-Loop
Beyond simple interrupt-before/after, nodes can yield with a `YieldRequest` containing a message, JSON schema, and `ResumeMode`. Resume with `graph.resume_with_input()` which validates input against the schema before continuing.

### 12. Dynamic Nodes
`DynamicNode<S>` and `ChildRunner<S>` enable imperative child node orchestration - dynamically invoke registered nodes at runtime rather than declaring static edges. Dynamic execution is atomic for checkpointing.

## Custom checkpointers

Implement the `Checkpointer` trait to keep checkpoints in your own store. The [API docs](https://docs.rs/takeln/latest/takeln/checkpoint/trait.Checkpointer.html) have the current signatures.

## Feature Flags

| Flag | Default | Description |
|------|---------|-------------|
| `postgres` | No | Enables `PostgresCheckpointer` backed by PostgreSQL via `sqlx` |
| `sqlite` | No | Enables `SqliteCheckpointer` backed by SQLite via `rusqlite` (bundled) |

## Status

takeln 0.12.1 is on [crates.io](https://crates.io/crates/takeln) and needs Rust 1.77 or newer. The `sqlite` feature with the patched SQLite needs Rust 1.89. It is pre-1.0, so the API can change between minor versions. See [what changed](CHANGELOG.md).

## Documentation

| Read | For |
|---|---|
| [GUIDE.md](GUIDE.md) | building your first workflow, step by step |
| [examples/](examples/) | 11 runnable programs, from a simple chain to crash recovery |
| [ARCHITECTURE.md](ARCHITECTURE.md) | how the engine works inside |
| [docs.rs/takeln](https://docs.rs/takeln) | the full API |

Copyright 2026 NMA Venture Capital GmbH, Hamburg. [Apache-2.0](LICENSE).

[Contributing](CONTRIBUTING.md) | [Code of conduct](CODE_OF_CONDUCT.md) | [Security](SECURITY.md) | [Changelog](CHANGELOG.md)
