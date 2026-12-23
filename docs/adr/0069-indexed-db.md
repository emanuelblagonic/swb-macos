# ADR 0069: IndexedDB

- Status: accepted (2026-12-23)
- Applies to: `crates/idb` (new), `crates/web/src/indexed_db/`, `crates/web/src/structured/stored.rs`,
  `crates/web/idl/indexed-db.idl`, `swb_engine::Page::set_databases`, `crates/swb/src/gui/{profile,remember}.rs`

## Context

Sites keep drafts, files, tokens and caches in `IndexedDB`: editors, mail, chats, games.
Many need it to start at all. swb had no `indexedDB`, and only `localStorage` stayed on
the disk. Chrome, Firefox and Safari have it.
The interfaces are new on all systems; only the macOS window keeps files.

## Decision

### 1. The databases are a crate without JavaScript

`swb-idb` has the databases, their queues and their files. `crates/web/src/indexed_db/`
has the objects of the API. The crate knows keys and bytes; the caller gives it a small
trait (`ValueOps`) that finds the key of an index in a value.

- `Databases` is one state behind one lock, shared by all tabs, frames and workers.
  Each script runtime is a `Client`. It gives requests and takes `Event`s. When the first
  event comes, the client's wake function sends a mail to the runtime through the port hub
  (as `postMessage` does), so no thread polls and an idle page uses no CPU.
- **A request runs at once**, under the lock, when its transaction has its stores. Memory
  is the state that counts; the disk gets a copy. Only the first use of a database, a
  commit and a delete wait for the disk, and only the client's events wait: no call of a
  page blocks on the disk.
- **Scheduling.** Each store has a queue in the order of creation: one writer or many
  readers. The end of a transaction looks only at the heads of its queues.
- **Undo.** A transaction keeps the old record of each key that it changed. An abort puts
  them back.
- **When a transaction commits** is decided by the web side, which knows when all events
  were delivered and no new request came.

### 2. Keys are strings of bytes

The order of the bytes is the order of the keys (number, date, string, binary, array). One
`memcmp` compares two keys, the map in memory and the file have the same form, and a key
that is 2,000 arrays deep needs no recursion. 2,001 is a `DataError`, as in Chrome.

### 3. Values are the bytes of the structured clone

`structured/stored.rs` writes a serialized value as bytes (its own format with a version)
and reads it back; it rejects what is damaged. An index finds its key in the bytes and
does not make objects, so no script can run there. The bytes of a `Blob` or `File` are
parts beside the value and are shared, not copied.

### 4. One file for each database

The folder `indexeddb` of the profile (ADR 0064) has one file per database: a magic
number, then frames (length, CRC-32, payload). The first frame has the storage key, the name
and the version, the second the stores and indexes; each other frame has the changes of one
transaction.

- **A transaction is there completely or not at all**: a frame without its whole length or
  with another checksum ends the file, which is cut there.
- `complete` fires when the frame is written to the system. `durability: 'strict'` waits
  for `fsync` too. A crash of swb loses nothing that was completed; a crash
  of the machine can lose the last transactions of the other durabilities.
- A version change, and a file more than twice as large as its records (and 1 MiB), is written as a new file that takes the place of the old one in one step.
- A file whose first frame is damaged names no database and is removed, with a warning in
  the log. A file of a later format, or one that cannot be read, stays untouched: new files
  get numbers above all others, and never take the place of a file that is not known.
- A start that cannot read a file does not know its database, so a page can make the database
  anew. When a later start reads both files, the newer one counts, and the older one is
  renamed to `<number>.old`: swb does not use it again, but the data is not lost. Only
  "Clear History and Site Data" removes it.
- **A write that fails** aborts its transaction. The state in memory goes back to what it was
  before, with the indexes that a version change deleted: they are forgotten only when the
  file is written. A database whose file cannot be removed or emptied is not deleted: the
  request gets an `error`. The tests let each step of the disk fail in turn.
- One thread does all the disk work, in order. It sleeps when there is nothing to do.
- Databases are read into memory whole at the first use. Those that nobody has open
  leave the memory when they hold more than 64 MiB.

An embedded database crate (`redb`, `fjall`, `sled`) was the alternative. It would bring
its own transactions, which do not fit (a scope of stores, a version change with undo), and
a second copy of the scheduling. The format here is 750 lines; the only
new dependency is `crc32fast` (MIT or Apache-2.0), which was in the tree already.

### 5. Where the databases live

- Without a profile (headless, replays, Linux) they are in memory and end with the page
  or the window. A navigation and a reload keep them.
- With the profile they are in its folder. The lock of the profile keeps a second swb
  process out; that one has databases in memory.
- "Clear History and Site Data" removes all databases, also the files that this version cannot
  read and those that were put aside. The disk does it right after the scan of the folder, so
  it also works when the browser ends at once. Open connections get `close`.
- The front end gives each page the databases, also the windows that a page opens.
- The key is the storage key: the origin of the frame, with the partition that
  `localStorage` has. An opaque origin gets a `SecurityError`. A worker, also one in a worker,
  has the storage key of its creator (`StorageOwner` in `engine/src/workers/mod.rs`), so a
  frame of another site does not reach the databases of its first party through a worker. A
  worker of a `blob:` URL has the origin of its creator; one of a `data:` URL has none.

### 6. Limits

| What | In memory | With files |
|---|---|---|
| one storage key | 256 MiB | 512 MiB |
| all | 512 MiB | 2 GiB (1 GiB of them in memory) |

Beyond that a request or a commit fails with a `QuotaExceededError`. A client may have
256 MiB of requests that wait and 32 MiB of results that it did not take; then its
transactions stop until it does. A transaction can keep old records and keys for its undo up
to twice the limit of the storage key. `navigator.storage.estimate()` gives the use and the
limit of the storage key, once it is known what is on the disk.

### 7. Behaviour is that of Chrome 159

Measured with a server on 127.0.0.1 (docs/testing.md, "IndexedDB"):
`crates/engine/tests/indexed_db/cases.json` has the lines that Chrome gives, with the texts
of the exceptions. Two values follow the standard and not Chrome:

- `composedPath()` of an event at a request has the request, the transaction and the
  database. Chrome gives only the target, though the event reaches all three.
- `new IDBVersionChangeEvent('x', { bubbles: true }).bubbles` is true. Chrome says false.

Virtual time: requests need no time, and a page that waits for the disk counts as
working. Databases in memory give the same order at each run.

## Consequences

- Missing: storage buckets, `navigator.storage.getDirectory()`, `usageDetails`;
  `persist()` and `persisted()` give `false`; no origin is removed when the
  disk is full; `dataLoss` is always `none`.
- `QuotaExceededError` is a `DOMException` with that name, not the interface of its own that
  Chrome 159 has.
- Names of databases, stores and indexes with lone surrogates get U+FFFD, because the
  bindings use Rust strings.
- One lock serves all databases: a long request of one tab holds up the others for its
  time.
- Two writers that always overlap can keep a file from being written anew.
- The files are not encrypted, like the cookies.
