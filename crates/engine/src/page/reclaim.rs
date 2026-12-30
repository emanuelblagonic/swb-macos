//! The memory of the nodes that left a document (ADR 0196): when the page looks for them.

use swb_dom::NodeId;
use swb_web::ScriptRuntime;

use super::Page;
use crate::document::DocumentState;
use crate::document::reclaim::ReclaimNeed;
use crate::frames::FrameId;

impl Page {
    /// The nodes of the document of `frame` that the page names: the input of the user and
    /// open panels. A removed element that was under the pointer is still the related target
    /// of the next event.
    fn nodes_named_in(&self, frame: FrameId) -> Vec<NodeId> {
        let mut nodes = Vec::new();
        let input = match &self.exchange {
            _ if frame == self.active_frame => Some(&self.input),
            Some(exchange) if frame == FrameId::TOP => Some(exchange.input()),
            _ => self.frame_inputs.get(&frame),
        };
        if let Some(input) = input {
            input.add_nodes(&mut nodes);
        }
        nodes.extend(self.file_chooser.waiting_input(frame));
        nodes.extend(self.choices.waiting_selects(frame));
        nodes.extend(self.pickers.waiting_fields(frame));
        nodes.extend(self.spin.as_ref().and_then(|spin| spin.node_in(frame)));
        nodes
    }

    /// Frees the nodes that left a document of the page and that nothing reaches, if a
    /// document made enough nodes since the last search. `idle`: the page has nothing else
    /// to do now; a busy page waits longer. One document for each call, because a search
    /// is a garbage collection of the scripts.
    pub(super) fn reclaim_nodes(&mut self, idle: bool) {
        if self.lent {
            return;
        }
        let due = self.frame_ids().into_iter().find(|&id| {
            let need = self.doc_of(id).map(DocumentState::reclaim_need);
            match need {
                Some(ReclaimNeed::Now) => true,
                Some(ReclaimNeed::WhenIdle) => idle,
                Some(ReclaimNeed::None) | None => false,
            }
        });
        let Some(frame) = due else {
            return;
        };
        let held = self.nodes_named_in(frame);
        if !self
            .doc_of_mut(frame)
            .is_some_and(|doc| doc.prepare_reclaim(held))
        {
            return;
        }
        let started = std::time::Instant::now();
        let freed = self
            .run_task_in(frame, ScriptRuntime::reclaim_nodes)
            .unwrap_or(0);
        if let Some(doc) = self.doc_of_mut(frame) {
            doc.note_reclaimed(started.elapsed());
            log::debug!(
                "{freed} nodes went, {} stay; the search took {:.1} ms",
                doc.node_count(),
                started.elapsed().as_secs_f64() * 1000.0
            );
        }
    }
}
