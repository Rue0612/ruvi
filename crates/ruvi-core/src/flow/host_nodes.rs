//! The nodes Ruvi itself adds to a plugin's flow (decision 0061).

use super::session::FlowSession;
use super::types::{FlowNodeState, HOST_NODE_PREFIX};

impl FlowSession {
    /// Replaces the nodes Ruvi itself added after the plugin's (their ids
    /// start with [`HOST_NODE_PREFIX`]). Returns whether they changed.
    pub fn set_host_nodes(&mut self, nodes: Vec<FlowNodeState>) -> bool {
        let is_host = |n: &&FlowNodeState| n.id.starts_with(HOST_NODE_PREFIX);
        if self.nodes.iter().filter(is_host).eq(&nodes) {
            return false;
        }
        self.nodes.retain(|n| !is_host(&n));
        self.nodes.extend(nodes);
        if self.node_index(&self.active_node).is_none() {
            self.active_node = self.nodes[0].id.clone();
            self.input = None;
        }
        self.bump_revision();
        true
    }
}

#[cfg(test)]
#[path = "host_nodes_tests.rs"]
mod tests;
