//! The late phase of a collection (`HostState::trace_late`): a host holds
//! objects back, learns which of them something else reaches, and reports
//! them then.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::cell::RefCell;

use swb_js::{Gc, HostState, Object, Runtime, RuntimeConfig, Tracer, Value};

/// Objects in pairs: a key, and the object that the host keeps while
/// something reaches the key.
#[derive(Default)]
struct HeldBack {
    kept: Vec<Value>,
    pairs: Vec<(Gc<Object>, Gc<Object>)>,
    /// What the last collection found: the keys that it reached.
    found: RefCell<Option<Vec<bool>>>,
}

impl HostState for HeldBack {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for value in &self.kept {
            tracer.value(*value);
        }
    }

    fn has_late_roots(&self) -> bool {
        !self.pairs.is_empty()
    }

    fn trace_late(&self, tracer: &mut Tracer<'_>) -> bool {
        let mut found = self.found.borrow_mut();
        match &*found {
            None => {
                for (key, value) in &self.pairs {
                    tracer.when_marked(*key, *value);
                }
                *found = Some(Vec::new());
                true
            }
            Some(marked) if marked.is_empty() => {
                let marked = self.pairs.iter().map(|(key, _)| tracer.is_marked(*key));
                *found = Some(marked.collect());
                for (key, value) in &self.pairs {
                    tracer.object(*key);
                    tracer.object(*value);
                }
                true
            }
            Some(_) => false,
        }
    }
}

#[test]
fn held_back_objects_are_found_through_each_other() {
    let mut rt = Runtime::new(RuntimeConfig::default()).unwrap();
    rt.set_host_data(HeldBack::default());
    let scope = rt.heap_mut().open_scope();
    let objects: Vec<Gc<Object>> = (0..7).map(|_| rt.new_plain_object(0).unwrap()).collect();
    rt.heap_mut().close_scope(scope).unwrap();
    let host = rt.host_data_mut::<HeldBack>().unwrap();
    // 0 reaches 1, and 1 reaches 2; nothing reaches 3 and 5.
    host.kept = vec![objects[0].into()];
    host.pairs = vec![
        (objects[1], objects[2]),
        (objects[0], objects[1]),
        (objects[3], objects[4]),
        (objects[5], objects[6]),
    ];
    rt.collect();
    let host = rt.host_data_mut::<HeldBack>().unwrap();
    assert_eq!(host.found.take(), Some(vec![true, true, false, false]));
    // The collection freed nothing that the host reported late.
    host.kept.extend(objects.iter().map(|&o| Value::from(o)));
    rt.collect();
    assert_eq!(rt.heap().stats().total_stale_roots, 0);
}
