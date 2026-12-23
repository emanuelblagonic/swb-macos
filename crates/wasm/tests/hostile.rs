//! Modules that are malformed, not valid, or made to use much time or memory.

mod common;

use std::time::Instant;

use common::{Builder, End, FUNCREF, I32, I64, Running, V128, VOID, i32c, s, u};
use swb_wasm::{Budget, LinkError, Module, Store, Trap};

#[test]
fn malformed_modules() {
    let error = |bytes: &[u8]| {
        Module::new(bytes.to_vec())
            .expect_err("an error")
            .to_string()
    };
    assert_eq!(error(b"\0as"), "expected 4 bytes, fell off end @+0");
    assert_eq!(
        error(b"abcdefgh"),
        "expected magic word 00 61 73 6d, found 61 62 63 64 @+0"
    );
    assert!(error(b"\0asm\x01\0\0\0\x01\xFF\xFF\xFF\xFF\x0F").contains("extends past end"));
    // Every prefix and every byte changed: an error or a module, no panic.
    let mut builder = Builder::new();
    builder.memory(1, 2);
    builder.tables.push(vec![FUNCREF, 0, 1]);
    builder.function("f", &[I32], &[I64], &[I64], &[0x20, 0, 0xAC, 0x22, 1]);
    builder
        .elements
        .push([&[0][..], &i32c(0), &[0x0B, 1, 0]].concat());
    builder
        .data
        .push([&[0][..], &i32c(0), &[0x0B, 1, 1]].concat());
    let bytes = builder.build();
    for end in 0..bytes.len() {
        let _ = Module::new(bytes[..end].to_vec());
    }
    for place in 0..bytes.len() {
        for value in 0..=255 {
            let mut bytes = bytes.clone();
            bytes[place] = value;
            if let Ok(module) = Module::new(bytes) {
                let mut store = Store::new(Budget::new(1 << 20));
                let _ = store.instantiate(&module, &[]);
            }
        }
    }
}

#[test]
fn messages_of_the_validator() {
    let error = |results: &[u8], body: &[u8]| {
        let mut builder = Builder::new();
        builder.function("f", &[I32], results, &[], body);
        builder.error()
    };
    let prefix = "Compiling function #0 failed: ";
    for (results, body, message) in [
        (
            &[][..],
            &[0x6A][..],
            "not enough arguments on the stack for i32.add (need 2, got 0)",
        ),
        (
            &[],
            &[0x20, 0, 0x42, 0, 0x6A],
            "i32.add[1] expected type i32, found i64.const of type i64",
        ),
        (
            &[I32],
            &[],
            "expected 1 elements on the stack for fallthru, found 0",
        ),
        (
            &[I32],
            &[0x42, 0],
            "type error in fallthru[0] (expected i32, got i64)",
        ),
        (&[], &[0x20, 3], "invalid local index: 3"),
        (&[], &[0x23, 3], "Invalid global index: 3"),
        (&[], &[0x0C, 3], "invalid branch depth: 3"),
        (&[], &[0x10, 9], "function index #9 is out of bounds"),
        (&[], &[0xFF], "Invalid opcode 0xff"),
        (&[], &[0x05], "else does not match an if"),
        (
            &[],
            &[0x20, 0, 0x28, 9, 0],
            "invalid alignment; expected maximum alignment is 2, actual alignment is 9",
        ),
        (
            &[],
            &[0x20, 0, 0x28, 2, 0],
            "memory index 0 exceeds number of declared memories (0)",
        ),
    ] {
        assert_eq!(error(results, body), format!("{prefix}{message}"));
    }
}

/// 2^32 - 1 locals in five bytes.
#[test]
fn huge_counts_of_locals() {
    let mut builder = Builder::new();
    let ty = builder.ty(&[], &[]);
    let locals = [&[1][..], &u(0xFFFF_FFFF), &[I64]].concat();
    builder.function_with("f", ty, &locals, &[]);
    assert_eq!(
        builder.error(),
        "Compiling function #0 failed: local count too large"
    );
}

/// Deep blocks compile and run in linear time and without recursion.
#[test]
fn deep_blocks() {
    let depth = 200_000;
    let mut body = [0x02, VOID].repeat(depth);
    body.extend([0x20, 0, 0x0D]);
    body.extend(u(depth as u64 - 1));
    body.extend(vec![0x0B; depth]);
    let mut builder = Builder::new();
    builder.function("f", &[I32], &[], &[], &body);
    let start = Instant::now();
    let mut running = builder.instance();
    assert_eq!(running.call("f", &[1]), End::Values(vec![]));
    assert!(start.elapsed().as_secs() < 10);
}

/// Many reads of one local that wait on the stack, then writes to it.
#[test]
fn waiting_reads() {
    let count = 60_000;
    let mut body = [0x20, 0].repeat(count);
    body.extend([0x41, 1, 0x21, 0].repeat(count));
    body.extend(vec![0x1A; count]);
    let mut builder = Builder::new();
    builder.function("f", &[I32], &[], &[], &body);
    let start = Instant::now();
    let mut running = builder.instance();
    assert_eq!(running.call("f", &[1]), End::Values(vec![]));
    assert!(start.elapsed().as_secs() < 10);
}

const TOO_MUCH: &str = "implementation limit: too many values in block types and calls";

/// Blocks of two bytes whose type has a thousand results.
#[test]
fn types_with_many_values() {
    let mut builder = Builder::new();
    let ty = builder.ty(&[], &[I32; 1000]);
    let block = [&[0x02][..], &s(i64::from(ty)), &[0x00, 0x0B, 0x00]].concat();
    builder.function("f", &[], &[], &[], &block.repeat(200_000));
    let start = Instant::now();
    assert_eq!(
        builder.error(),
        format!("Compiling function #0 failed: {TOO_MUCH}")
    );
    assert!(start.elapsed().as_secs() < 10);
}

/// A function whose jumps are longer than the offsets of the joined
/// instructions.
#[test]
fn far_jumps() {
    let mut body = vec![0x02, VOID, 0x20, 0, 0x41, 5, 0x46, 0x0D, 0];
    body.extend([0x20, 0, 0x41, 3, 0x6A, 0x21, 0].repeat(50_000));
    body.extend([0x0B, 0x20, 0]);
    let mut builder = Builder::new();
    builder.function("f", &[I32], &[I32], &[], &body);
    let mut running = builder.instance();
    assert_eq!(running.value("f", &[5]), 5);
    assert_eq!(running.value("f", &[6]), 150_006);
}

#[test]
fn memory_has_a_budget() {
    let mut builder = Builder::new();
    builder.memory(100, 65_536);
    builder.function("grow", &[I32], &[I32], &[], &[0x20, 0, 0x40, 0]);
    let module = builder.module();
    let mut store = Store::new(Budget::new(200 * 65_536));
    store.instantiate(&module, &[]).expect("100 of 200 pages");
    assert!(matches!(
        store.instantiate(&module, &[]),
        Err(LinkError::Memory(_))
    ));
    let mut running = builder.instance();
    assert_eq!(running.value("grow", &[16_284]), 0xFFFF_FFFF);
    assert_eq!(running.value("grow", &[10]), 100);
    // One page at a time is not quadratic.
    let start = Instant::now();
    for size in 110..4_000 {
        assert_eq!(running.value("grow", &[1]), size);
    }
    assert!(start.elapsed().as_secs() < 10);
}

#[test]
fn large_tables() {
    let mut builder = Builder::new();
    builder
        .tables
        .push([&[FUNCREF, 0][..], &u(10_000_000)].concat());
    builder.function("f", &[], &[I32], &[], &[0xFC, 16, 0]);
    assert_eq!(builder.instance().value("f", &[]), 10_000_000);
    builder.tables[0] = [&[FUNCREF, 0][..], &u(10_000_001)].concat();
    assert_ne!(builder.error(), "valid");
}

/// A large module: the checks run on several threads and give the error of
/// the first function that has one.
#[test]
fn the_first_error_wins() {
    let mut builder = Builder::new();
    let good = [0x20, 0, 0x41, 3, 0x6A, 0x21, 0].repeat(200);
    let bad = [&good[..], &[0x6A]].concat();
    for index in 0..1_000 {
        let body = if index == 500 || index == 900 {
            &bad
        } else {
            &good
        };
        builder.function(&format!("f{index}"), &[I32], &[], &[], body);
    }
    assert!(
        builder
            .error()
            .starts_with("Compiling function #500 failed: not enough arguments")
    );
}

/// Instructions that do much work look at the clock, also in code without a
/// loop, and say how much work they did.
#[test]
fn bulk_instructions_look_at_the_clock() {
    const COUNT: i32 = 32 << 20;
    let mut builder = Builder::new();
    builder.memory(1_024, 1_024);
    builder
        .tables
        .push([&[FUNCREF, 0][..], &u(4_000_000)].concat());
    // Two passive segments: a megabyte, and references to the function 0.
    builder
        .data
        .push([&[1][..], &u(1 << 20), &vec![7; 1 << 20]].concat());
    builder
        .elements
        .push([&[1, 0][..], &u(1 << 20), &vec![0; 1 << 20]].concat());
    let row =
        |values: [i32; 3], operator: &[u8]| [values.map(i32c).concat(), operator.to_vec()].concat();
    let fill_table = [
        &i32c(0)[..],
        &[0xD0, FUNCREF],
        &i32c(4_000_000),
        &[0xFC, 17, 0],
    ]
    .concat();
    // The instruction, and the steps that it counts at least.
    let cases = [
        ("fill", row([0, 1, COUNT], &[0xFC, 11, 0]), 2_000_000),
        ("copy", row([5, 0, COUNT], &[0xFC, 10, 0, 0]), 2_000_000),
        ("init", row([0, 0, 1 << 20], &[0xFC, 8, 0, 0]), 65_536),
        ("table_fill", fill_table, 1_000_000),
        (
            "table_copy",
            row([1, 0, 3_999_999], &[0xFC, 14, 0, 0]),
            900_000,
        ),
        (
            "table_init",
            row([0, 0, 1 << 20], &[0xFC, 12, 0, 0]),
            260_000,
        ),
    ];
    for (name, body, _) in &cases {
        let body = [body.repeat(20), vec![0x41, 9]].concat();
        builder.function(name, &[], &[I32], &[], &body);
    }
    let mut running = builder.instance();
    for (name, _, steps) in cases {
        (running.polls, running.steps) = (0, 0);
        assert_eq!(running.value(name, &[]), 9);
        // What is left of the last interval is not counted.
        assert!(
            running.steps + (1 << 19) >= 20 * steps,
            "{name}: {}",
            running.steps
        );
        assert!(running.polls >= 2, "{name}: {}", running.polls);
    }
    // The clock stops the code between two of them.
    running.max_polls = 0;
    assert_eq!(running.call("fill", &[]), End::Values(vec![]));
}

/// A module with a tag of a thousand vectors, which `throws` throws.
fn large_exceptions() -> (Builder, u32) {
    let mut builder = Builder::new();
    let ty = builder.ty(&[V128; 1_000], &[]);
    builder.tags.push([&[0][..], &u(u64::from(ty))].concat());
    let zero = [&[0xFD, 12][..], &[0; 16]].concat();
    let body = [zero.repeat(1_000), vec![0x08, 0]].concat();
    let throws = builder.function("throws", &[], &[], &[], &body);
    (builder, throws)
}

/// Exceptions count in the budget with their values, dead ones give it back,
/// and live ones end the code.
#[test]
fn exceptions_have_a_budget() {
    let (mut builder, throws) = large_exceptions();
    // for (i = 50,000; i; i--) try { throws() } catch_all {}: 800 MB.
    let call = [&[0x10][..], &u(u64::from(throws))].concat();
    let body = [
        &[0x03, VOID, 0x06, VOID][..],
        &call,
        &[0x19, 0x0B, 0x20, 0, 0x41, 1, 0x6B, 0x22, 0, 0x0D, 0, 0x0B],
        &[0x20, 0],
    ]
    .concat();
    builder.function("dead", &[I32], &[I32], &[], &body);
    // f(n): keep = catch_all_ref { throws() }; if n { f(n - 1) }; throw_ref keep
    let own = throws + 2;
    let keep = [
        &[0x02, 0x69, 0x1F, VOID, 1, 3, 0][..],
        &call,
        &[0x0B, 0x00, 0x0B, 0x21, 1],
        &[0x20, 0, 0x04, VOID, 0x20, 0, 0x41, 1, 0x6B, 0x10],
        &u(u64::from(own)),
        &[0x0B, 0x20, 1, 0x0A],
    ]
    .concat();
    builder.function("live", &[I32], &[], &[0x69], &keep);
    let budget = Budget::new(64 << 20);
    let mut running = Running::with_budget(&builder.module(), &[], budget.clone());
    assert_eq!(running.value("dead", &[50_000]), 0);
    assert!(running.polls > 50, "{}", running.polls);
    assert!(matches!(running.call("live", &[100]), End::Exception(..)));
    assert_eq!(
        running.call("live", &[10_000]),
        End::Trap(Trap::OutOfMemory)
    );
    // The room comes back.
    assert_eq!(running.value("dead", &[10_000]), 0);
    running.store.begin_marking(&mut |_| {});
    running.store.sweep(&mut |_| {});
    assert!(budget.used() < 1 << 20, "{}", budget.used());
}

/// A throw in a function with many handlers looks at each of them.
#[test]
fn many_handlers() {
    let mut builder = Builder::new();
    let ty = builder.ty(&[], &[]);
    builder.tags.push([&[0][..], &u(u64::from(ty))].concat());
    let body = [
        // Handlers that do not cover the loop below.
        &[0x06, VOID, 0x01, 0x19, 0x0B].repeat(100_000)[..],
        &[0x03, VOID, 0x06, VOID, 0x08, 0, 0x19, 0x0B, 0x0C, 0, 0x0B],
    ]
    .concat();
    builder.function("f", &[], &[], &[], &body);
    let mut running = builder.instance();
    running.max_polls = 100;
    let start = Instant::now();
    assert_eq!(running.call("f", &[]), End::Values(vec![]));
    assert!(start.elapsed().as_secs() < 10);
}

/// The values of a `try_table` handler go to the results of the function,
/// above its locals: they need registers too.
#[test]
fn handlers_need_registers() {
    let error = |vectors: u32| {
        let (mut builder, throws) = large_exceptions();
        let ty = builder.ty(&[], &[V128; 1_000]);
        let body = [
            &[0x1F, VOID, 1, 0, 0, 0, 0x10][..],
            &u(u64::from(throws)),
            &[0x0B, 0x00],
        ]
        .concat();
        let locals = [&[1][..], &u(u64::from(vectors)), &[V128]].concat();
        builder.function_with("f", ty, &locals, &body);
        let error = builder.error();
        if error == "valid" {
            let end = builder.instance().call("f", &[]);
            assert_eq!(end, End::Values(vec![0; 2_000]));
        }
        error
    };
    assert_eq!(error(31_500), "valid");
    assert_eq!(
        error(31_501),
        "Compiling function #1 failed: implementation limit: too many operands"
    );
}

/// Catch clauses and tail calls of a few bytes compare a thousand types.
#[test]
fn comparisons_of_long_types() {
    let start = Instant::now();
    let failed = |index| format!("Compiling function #{index} failed: {TOO_MUCH}");
    let (mut builder, _) = large_exceptions();
    let ty = builder.ty(&[], &[V128; 1_000]);
    let count = 300_000;
    let body = [
        &[0x1F, VOID][..],
        &u(count),
        &[0, 0, 0].repeat(count as usize),
        &[0x0B, 0x00],
    ]
    .concat();
    builder.function_with("f", ty, &[0], &body);
    assert_eq!(builder.error(), failed(1));
    let mut builder = Builder::new();
    let ty = builder.ty(&[], &[I32; 1_000]);
    builder.function_with("f", ty, &[0], &[0x12, 0].repeat(300_000));
    assert_eq!(builder.error(), failed(0));
    assert!(start.elapsed().as_secs() < 10);
}
