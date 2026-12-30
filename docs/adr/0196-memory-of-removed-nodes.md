# ADR 0196: The memory of removed nodes comes back

- Status: accepted (2026-12-30)
- Applies to: `crates/dom` (`tree.rs`, `reclaim.rs`), `crates/web` (`reach.rs`, `reclaim.rs`), `crates/engine`
  (`document/reclaim.rs`, `page/reclaim.rs`)
- Replaces: "Node lifetime" in ADR 0028 section 3

## Context

A node stayed in the arena until its document went, also when no script could reach it any more. That was simple and
safe: everything names nodes by id, and an id was good for good. The price came with time. A page that builds its content
anew for hours grew without end, and after 1,048,576 nodes ever made its scripts could make no more (`NodeLimit`).

ADR 0028 planned the way out: ids with a generation, and a collection that finds the detached trees that nothing reaches.
Such a search exists since the animations and canvases of removed elements go (`reach.rs`, ADR 0044 section 24, ADR 0051
section 7).

## Decision

**Ids.** A `NodeId` has the number of a slot (21 bits) and the generation of the slot (11 bits). A slot that is freed takes
the next generation. After 2,047 generations a slot is not used again. So an id of a node that went never names another
node: it reads as an empty detached comment, as the id of a node that moved to another document does. It cannot be
inserted (`NotFound`). Only a table that is indexed by slot can mix two nodes up; there are two that outlive a pass, the
wrappers (which have the id beside the object) and the styles (which are cleared when a node goes).

An id does not tell the age of a node any more: a node in a used slot has a larger id than a later one in a new slot. The callbacks of
form-associated elements come in the order of the upgrades, so each element gets a number there. Free slots are taken from the
smallest one on, which keeps the order in the usual case.

**What goes.** The unit is the detached tree with its shadow trees and template contents, because the DOM leads from each
node to all others of the tree. A document that a script made is a tree of its own; other trees lead to their node
document. One full collection of the scripts answers which trees are reached:

- by an object of a node (its wrapper, its `style`, its `classList`), as before;
- by a word: an object that names a node without its wrapper (an item of a static `NodeList`, a mutation record, a range,
  an iterator, an XPath result) tells the collector the id;
- by another tree that the engine needs with it: an editing host leads to the nodes that an undo in it puts back, so a
  removed editor keeps its history as long as a script has it, and both go together;
- by its observers, the other way round: a tree leads to the mutation, resize and intersection observers that observe only
  nodes of such trees. Before, an observer held itself while it had a target, and its callback held the page's objects.

**What holds a tree besides scripts.** Work that needs the node again: events and tasks that are queued for it, scripts and
images that load, media that plays or loads, animations and scrolls with an event to come, live ranges, the element with
the focus, the lock of the pointer. The page holds what its input state names (an element that was under the pointer is still the
related target of the next event after it was removed) and the fields whose panels are open. Each table names its nodes (`waiting_nodes`, `nodes_in_use`).
The tasks do it in an exhaustive `match`: a new task does not compile until someone decides.

**When.** Between two tasks, after enough new nodes: 10,000, or half as many as the document had after the last search,
but at most a quarter of the room that is left in the arena. New texts count too (16 MiB). When a limit refused a node, the page
searches too. A page that needs almost all of its nodes would then spend its time on searches. So in a document that is nearly
full the page gets at least the duration of the last search for itself, unless three quarters of the last room are used, and 20
times that duration if there are few new nodes. The page searches when it has nothing else to do,
and at twice as many nodes also when it is busy. It first counts the detached nodes, which costs little, and skips the
collection if they are few. A document whose parser runs waits, because the parser names open elements.

## Alternatives

- *A reference count for each node.* Every part of the engine that names a node would have to count, and cycles through
  scripts (a listener that closes over its element) would stay.
- *Weak wrappers.* A wrapper that nothing names could go alone. It saves less than the whole tree and does not bring the
  node back; expandos and identity need care. It can come later.

## Measured

A page that replaces 200 rows (1,000 nodes with 200 listeners) in each round, with a cycle through a listener, in a window of 800 × 600. The
largest memory of the process on an M-series Mac, one run each:

| Rounds | Before | After |
|---|---|---|
| 10 | 64 MB | 64 MB |
| 100 | 112 MB | 75 MB |
| 300 | 222 MB | 77 MB |
| 800 | 452 MB | 77 MB |

The search takes 5 ms on this page (20,000 nodes go, 1,000 stay). On a page of a forum with 58,000 nodes it took 52 ms, once in 12
seconds; with 300,000 detached trees that a script keeps, 160 ms.

## Consequences

- A page that replaces its content has a memory that stays the same, see "Measured".
- `WeakRef` and `FinalizationRegistry` see removed elements go.
- A node that a script makes and drops within one task counts until the end of the task: a loop that makes more than
  1,048,576 nodes in one task still ends with an error.
- A `MediaSource` that is attached to an element holds it, so a page has to detach its players (`src = ""`).
- In a build with debug assertions `SWB_RECLAIM_STRESS=1` searches in every turn of the event loop. A table that names a
  node which it does not hold shows in the tests of the engine that way (docs/testing.md).
