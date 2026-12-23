//! A process dies mid-run; the next process carries on where it stopped.
//!
//! Run the same command twice:
//!   cargo run --features sqlite --example survive_crash
//!
//! The first run finishes `fetch` and then aborts inside `summarise`. The second
//! run loads the checkpoint from SQLite and goes straight to `summarise`.

use async_trait::async_trait;
use takeln::{Checkpointer, Graph, GraphError, Node, NodeContext, NodeOutput, SqliteCheckpointer};

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct Report {
    done: Vec<String>,
}

struct Step {
    name: &'static str,
    crash: bool,
}

#[async_trait]
impl Node<Report> for Step {
    async fn call(&self, _ctx: NodeContext, mut state: Report) -> Result<NodeOutput<Report>, GraphError> {
        println!("[{}] running", self.name);
        if self.crash {
            println!("[{}] process killed", self.name);
            std::process::abort();
        }
        state.done.push(self.name.to_string());
        Ok(NodeOutput::bare(state))
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let db = std::env::temp_dir().join("takeln-survive-crash.db");
    let store = SqliteCheckpointer::<Report>::new(db.to_str().ok_or("temp path is not UTF-8")?)?;
    let resuming = store.load_state("report-1".to_string()).await?.is_some();

    let step = |name, crash| Step { name, crash };
    let graph = Graph::builder()
        .node("fetch", step("fetch", false))
        .node("summarise", step("summarise", !resuming))
        .node("publish", step("publish", false))
        .edge("fetch", "summarise")
        .edge("summarise", "publish")
        .edge("publish", "__END__")
        .build();

    let report = if resuming {
        println!("checkpoint found, resuming");
        graph.resume("report-1", &store, None).await?.ok_or("no checkpoint")?
    } else {
        graph.run("report-1", Report::default(), "fetch", &store, None).await?
    };

    println!("done: {}", report.done.join(" -> "));
    std::fs::remove_file(&db)?; // so the demo can be repeated
    Ok(())
}
