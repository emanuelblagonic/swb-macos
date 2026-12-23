//! Modules that run: control flow, calls, memory, tables, exceptions,
//! vectors. The expected values were compared with Chromium 159 or follow
//! from the specification.

mod common;

use common::{
    Builder, EXTERNREF, End, F32, F64, FUNCREF, I32, I64, Running, V128, VOID, i32c, s, u,
};
use swb_wasm::{Entity, Reference, Trap};

/// `fib(n)` by recursion.
fn fib() -> Vec<u8> {
    [
        &[0x20, 0][..],
        &i32c(2),
        &[0x48, 0x04, I32, 0x20, 0, 0x05, 0x20, 0],
        &i32c(1),
        &[0x6B, 0x10, 0, 0x20, 0],
        &i32c(2),
        &[0x6B, 0x10, 0, 0x6A, 0x0B],
    ]
    .concat()
}

#[test]
fn recursion() {
    let mut builder = Builder::new();
    builder.function("fib", &[I32], &[I32], &[], &fib());
    let mut running = builder.instance();
    assert_eq!(running.value("fib", &[20]), 6765);
    assert_eq!(running.value("fib", &[1]), 1);
}

/// The sum of the numbers from 1 to n, in the forms of loop that compilers
/// make.
#[test]
fn loops() {
    let mut builder = Builder::new();
    // do { sum += i } while (++i <= n), with a local.tee.
    let body = [
        &i32c(1)[..],
        &[
            0x21, 1, 0x03, VOID, 0x20, 1, 0x20, 2, 0x6A, 0x21, 2, 0x20, 1,
        ],
        &i32c(1),
        &[0x6A, 0x22, 1, 0x20, 0, 0x4C, 0x0D, 0, 0x0B, 0x20, 2],
    ]
    .concat();
    builder.function("sum", &[I32], &[I32], &[I32, I32], &body);
    // block { loop { if !(i < n) break; sum += i; i += 1; continue } }
    let body = [
        &[
            0x02, VOID, 0x03, VOID, 0x20, 1, 0x20, 0, 0x48, 0x45, 0x0D, 1,
        ][..],
        &[
            0x20, 2, 0x20, 1, 0xAD, 0x7C, 0x21, 2, 0x20, 1, 0x41, 1, 0x6A, 0x21, 1,
        ],
        &[0x0C, 0, 0x0B, 0x0B, 0x20, 2],
    ]
    .concat();
    builder.function("while", &[I32], &[I64], &[I32, I64], &body);
    let mut running = builder.instance();
    assert_eq!(running.value("sum", &[100]), 5050);
    assert_eq!(running.value("while", &[100_000]), 4_999_950_000);
}

/// A local that changes while its old value waits on the stack.
#[test]
fn values_that_wait_keep_their_local() {
    let mut builder = Builder::new();
    // a, (b, a = b + 1), a * 100 + old a * 10 + ...
    let body = [
        0x20, 0, 0x20, 0, 0x20, 0, 0x41, 1, 0x6A, 0x22, 0, 0x6A, 0x6A, 0x20, 0, 0x41, 10, 0x6C,
        0x6A,
    ];
    builder.function("f", &[I32], &[I32], &[], &body);
    // swap(a, b) and return a - b.
    let body = [0x20, 0, 0x20, 1, 0x21, 0, 0x21, 1, 0x20, 0, 0x20, 1, 0x6B];
    builder.function("swap", &[I32, I32], &[I32], &[], &body);
    let mut running = builder.instance();
    assert_eq!(running.value("f", &[5]), 5 + 5 + 6 + 60);
    assert_eq!(running.value("swap", &[3, 10]), 7);
}

/// Blocks with several results, `br_table` with values, and jumps out of the
/// function.
#[test]
fn branches_carry_values() {
    let mut builder = Builder::new();
    let pair = builder.ty(&[], &[I32, I64]);
    let body = [
        &[0x02][..],
        &s(i64::from(pair)),
        &[
            0x41, 1, 0x41, 7, 0x42, 9, 0x20, 0, 0x0D, 0, 0x1A, 0x1A, 0x1A, 0x41, 3, 0x42, 4, 0x0B,
        ],
        &[0xA7, 0x6A],
    ]
    .concat();
    builder.function("pair", &[I32], &[I32], &[], &body);
    // switch (n) { case 0: 10; case 1: 11; default: return 12 } + 1
    let body = [
        &[
            0x02, I32, 0x02, I32, 0x41, 10, 0x20, 0, 0x0E, 2, 0, 1, 2, 0x0B, 0x41, 5, 0x6A, 0x0B,
        ][..],
        &[0x41, 1, 0x6A],
    ]
    .concat();
    builder.function("table", &[I32], &[I32], &[], &body);
    let mut running = builder.instance();
    assert_eq!(running.value("pair", &[1]), 16);
    assert_eq!(running.value("pair", &[0]), 7);
    assert_eq!(running.value("table", &[0]), 16);
    assert_eq!(running.value("table", &[1]), 11);
    assert_eq!(running.value("table", &[2]), 10);
    assert_eq!(running.value("table", &[u64::from(u32::MAX)]), 10);
}

#[test]
fn several_results() {
    let mut builder = Builder::new();
    builder.function("swap", &[I32, I64], &[I64, I32], &[], &[0x20, 1, 0x20, 0]);
    builder.function(
        "use",
        &[],
        &[I32],
        &[],
        &[0x41, 1, 0x42, 2, 0x10, 0, 0x1A, 0xA7],
    );
    let mut running = builder.instance();
    assert_eq!(running.call("swap", &[1, 2]), End::Values(vec![2, 1]));
    assert_eq!(running.value("use", &[]), 2);
}

#[test]
fn memory_accesses() {
    let mut builder = Builder::new();
    builder.memory(1, 3);
    builder
        .data
        .push([&[0][..], &i32c(16), &[0x0B, 4, 1, 2, 3, 0x84]].concat());
    builder.data.push(vec![1, 3, 7, 8, 9]);
    let access = |op: u8, offset: u64| [&[0x20, 0, op, 0][..], &u(offset)].concat();
    builder.function("load32", &[I32], &[I32], &[], &access(0x28, 0));
    builder.function("load8s", &[I32], &[I32], &[], &access(0x2C, 0));
    builder.function("load8s64", &[I32], &[I64], &[], &access(0x30, 3));
    builder.function("far", &[I32], &[I32], &[], &access(0x28, 0xFFFF_FFF0));
    builder.function("grow", &[I32], &[I32], &[], &[0x20, 0, 0x40, 0]);
    builder.function("size", &[], &[I32], &[], &[0x3F, 0]);
    builder.function(
        "store",
        &[I32, I32],
        &[],
        &[],
        &[0x20, 0, 0x20, 1, 0x36, 2, 0],
    );
    // memory.init 1; data.drop 1
    builder.function(
        "init",
        &[I32, I32, I32],
        &[],
        &[],
        &[0x20, 0, 0x20, 1, 0x20, 2, 0xFC, 8, 1, 0],
    );
    builder.function("drop", &[], &[], &[], &[0xFC, 9, 1]);
    let args = [0x20, 0, 0x20, 1, 0x20, 2];
    builder.function(
        "copy",
        &[I32, I32, I32],
        &[],
        &[],
        &[&args[..], &[0xFC, 10, 0, 0]].concat(),
    );
    builder.function(
        "fill",
        &[I32, I32, I32],
        &[],
        &[],
        &[&args[..], &[0xFC, 11, 0]].concat(),
    );
    let mut running = builder.instance();
    let out = End::Trap(Trap::MemoryOutOfBounds);
    let done = End::Values(vec![]);
    assert_eq!(running.value("load32", &[16]), 0x8403_0201);
    assert_eq!(running.value("load8s", &[19]), 0xFFFF_FF84);
    assert_eq!(running.value("load8s64", &[16]), 0xFFFF_FFFF_FFFF_FF84);
    assert_eq!(running.value("load32", &[65_532]), 0);
    assert_eq!(running.call("load32", &[65_533]), out);
    assert_eq!(running.call("load32", &[0xFFFF_FFFF]), out);
    assert_eq!(running.call("far", &[0x20]), out);
    assert_eq!(running.value("grow", &[1]), 1);
    assert_eq!(running.value("size", &[]), 2);
    assert_eq!(running.value("load32", &[65_533]), 0);
    assert_eq!(running.value("grow", &[2]), 0xFFFF_FFFF);
    assert_eq!(running.value("grow", &[0xFFFF_FFFF]), 0xFFFF_FFFF);
    assert_eq!(running.call("store", &[131_068, 5]), done);
    assert_eq!(running.call("store", &[131_069, 5]), out);
    assert_eq!(running.call("init", &[100, 1, 2]), done);
    assert_eq!(running.value("load32", &[99]), 0x0009_0800);
    assert_eq!(running.call("init", &[100, 1, 3]), out);
    assert_eq!(running.call("copy", &[101, 100, 2]), done);
    assert_eq!(running.value("load32", &[100]), 0x0009_0808);
    assert_eq!(running.call("copy", &[131_071, 0, 2]), out);
    assert_eq!(running.call("copy", &[131_072, 131_072, 0]), done);
    assert_eq!(running.call("copy", &[131_073, 0, 0]), out);
    assert_eq!(running.call("fill", &[100, 0x1FF, 4]), done);
    assert_eq!(running.value("load32", &[100]), 0xFFFF_FFFF);
    assert_eq!(running.call("drop", &[]), done);
    assert_eq!(running.call("init", &[0, 0, 1]), out);
    assert_eq!(running.call("init", &[0, 0, 0]), done);
}

/// The forms of array access that the compiler joins.
#[test]
fn joined_accesses() {
    let mut builder = Builder::new();
    builder.memory(1, 1);
    // base[i] = i * 3 for i in 0..n; then the sum.
    let body = [
        &[
            0x03, VOID, 0x20, 0, 0x20, 2, 0x41, 2, 0x74, 0x6A, 0x20, 2, 0x41, 3, 0x6C,
        ][..],
        &[
            0x36, 2, 8, 0x20, 2, 0x41, 1, 0x6A, 0x22, 2, 0x20, 1, 0x49, 0x0D, 0, 0x0B,
        ],
        &[
            0x41, 0, 0x21, 2, 0x03, VOID, 0x20, 3, 0x20, 0, 0x20, 2, 0x41, 2, 0x74, 0x6A,
        ],
        &[
            0x28, 2, 8, 0x6A, 0x21, 3, 0x20, 2, 0x41, 1, 0x6A, 0x22, 2, 0x20, 1, 0x47, 0x0D, 0,
            0x0B,
        ],
        &[0x20, 3],
    ]
    .concat();
    builder.function("sum", &[I32, I32], &[I32], &[I32, I32], &body);
    // A shift by 5 is not part of an access; the address wraps.
    let body = [0x20, 0, 0x20, 1, 0x41, 5, 0x74, 0x6A, 0x2D, 0, 4];
    builder.function("far", &[I32, I32], &[I32], &[], &body);
    let mut running = builder.instance();
    assert_eq!(running.value("sum", &[64, 100]), 3 * 4950);
    assert_eq!(running.value("far", &[8, 2]), 3);
    assert_eq!(running.value("far", &[0xFFFF_FFE8, 3]), 3);
    assert_eq!(
        running.call("far", &[0, 0x07FF_FFFF]),
        End::Trap(Trap::MemoryOutOfBounds)
    );
}

#[test]
fn numbers() {
    let mut builder = Builder::new();
    let two = [0x20, 0, 0x20, 1];
    let mut binary = |name: &str, ty: u8, result: u8, op: &[u8]| {
        builder.function(name, &[ty, ty], &[result], &[], &[&two[..], op].concat());
    };
    binary("div", I32, I32, &[0x6D]);
    binary("rem", I32, I32, &[0x6F]);
    binary("div64", I64, I64, &[0x7F]);
    binary("rotr", I32, I32, &[0x78]);
    binary("shr64", I64, I64, &[0x87]);
    binary("min", F64, F64, &[0xA4]);
    binary("copysign", F32, F32, &[0x98]);
    binary("gt", F64, I32, &[0x64]);
    let one = [0x20, 0];
    let mut unary = |name: &str, ty: u8, result: u8, op: &[u8]| {
        builder.function(name, &[ty], &[result], &[], &[&one[..], op].concat());
    };
    unary("trunc", F64, I32, &[0xAA]);
    unary("sat", F64, I32, &[0xFC, 2]);
    unary("satu", F64, I64, &[0xFC, 7]);
    unary("extend", I32, I64, &[0xAC]);
    unary("extend8", I32, I32, &[0xC0]);
    unary("nearest", F64, F64, &[0x9E]);
    unary("convert", I64, F32, &[0xB5]);
    let mut running = builder.instance();
    let low = u64::from(i32::MIN as u32);
    let minus = u64::from(u32::MAX);
    assert_eq!(
        running.value("div", &[u64::from(-7_i32 as u32), 2]),
        u64::from(-3_i32 as u32)
    );
    assert_eq!(running.call("div", &[1, 0]), End::Trap(Trap::DivideByZero));
    assert_eq!(
        running.call("div", &[low, minus]),
        End::Trap(Trap::DivideUnrepresentable)
    );
    assert_eq!(running.value("rem", &[low, minus]), 0);
    assert_eq!(
        running.call("rem", &[1, 0]),
        End::Trap(Trap::RemainderByZero)
    );
    assert_eq!(
        running.call("div64", &[1 << 63, u64::MAX]),
        End::Trap(Trap::DivideUnrepresentable)
    );
    assert_eq!(running.value("rotr", &[1, 33]), low);
    assert_eq!(running.value("shr64", &[1 << 63, 127]), u64::MAX);
    let f = f64::to_bits;
    assert_eq!(running.value("min", &[f(0.0), f(-0.0)]), f(-0.0));
    assert_eq!(
        running.value("copysign", &[u64::from(1.5_f32.to_bits()), 0x8000_0000]),
        u64::from((-1.5_f32).to_bits())
    );
    assert_eq!(running.value("gt", &[f(2.0), f(1.0)]), 1);
    assert_eq!(running.value("gt", &[f(f64::NAN), f(1.0)]), 0);
    assert_eq!(running.value("trunc", &[f(-1.9)]), minus);
    assert_eq!(
        running.call("trunc", &[f(3e9)]),
        End::Trap(Trap::FloatUnrepresentable)
    );
    assert_eq!(running.value("sat", &[f(3e9)]), 0x7FFF_FFFF);
    assert_eq!(running.value("satu", &[f(-5.0)]), 0);
    assert_eq!(running.value("extend", &[minus]), u64::MAX);
    assert_eq!(running.value("extend8", &[0x180]), 0xFFFF_FF80);
    assert_eq!(running.value("nearest", &[f(2.5)]), f(2.0));
    assert_eq!(
        running.value("convert", &[u64::MAX]),
        u64::from(1.844_674_4e19_f32.to_bits())
    );
}

/// A module with a table of three functions, one of them of another type.
fn table_module() -> Builder {
    let mut builder = Builder::new();
    let ty = u64::from(builder.ty(&[I32], &[I32]));
    builder.tables.push(vec![FUNCREF, 1, 4, 6]);
    builder.function("inc", &[I32], &[I32], &[], &[0x20, 0, 0x41, 1, 0x6A]);
    builder.function("dec", &[I32], &[I32], &[], &[0x20, 0, 0x41, 1, 0x6B]);
    builder.function("other", &[], &[], &[], &[]);
    let call = [&[0x20, 1, 0x20, 0, 0x11][..], &u(ty), &[0]].concat();
    builder.function("call", &[I32, I32], &[I32], &[], &call);
    builder
        .elements
        .push([&[0][..], &i32c(0), &[0x0B, 3, 0, 1, 2]].concat());
    builder
}

#[test]
fn tables() {
    let mut builder = table_module();
    builder.function("get", &[I32], &[I32], &[], &[0x20, 0, 0x25, 0, 0xD1]);
    builder.function("set", &[I32], &[], &[], &[0x20, 0, 0xD2, 0, 0x26, 0]);
    builder.function("size", &[], &[I32], &[], &[0xFC, 16, 0]);
    builder.function(
        "grow",
        &[I32],
        &[I32],
        &[],
        &[0xD0, 0x70, 0x20, 0, 0xFC, 15, 0],
    );
    let three = [0x20, 0, 0x20, 1, 0x20, 2];
    let bulk = |op: &[u8]| [&three[..], op].concat();
    builder.function("copy", &[I32; 3], &[], &[], &bulk(&[0xFC, 14, 0, 0]));
    builder.function("init", &[I32; 3], &[], &[], &bulk(&[0xFC, 12, 1, 0]));
    builder.elements.push(vec![1, 0, 2, 1, 1]);
    let mut running = builder.instance();
    let bounds = End::Trap(Trap::TableOutOfBounds);
    let done = End::Values(vec![]);
    assert_eq!(running.value("call", &[0, 5]), 6);
    assert_eq!(running.value("call", &[1, 5]), 4);
    assert_eq!(
        running.call("call", &[2, 5]),
        End::Trap(Trap::SignatureMismatch)
    );
    assert_eq!(running.call("call", &[3, 5]), End::Trap(Trap::NullFunction));
    assert_eq!(running.call("call", &[4, 5]), bounds);
    assert_eq!(running.value("get", &[3]), 1);
    assert_eq!(running.call("set", &[3]), done);
    assert_eq!(running.value("get", &[3]), 0);
    assert_eq!(running.value("call", &[3, 5]), 6);
    assert_eq!(running.call("set", &[4]), bounds);
    assert_eq!(running.value("grow", &[2]), 4);
    assert_eq!(running.value("grow", &[1]), 0xFFFF_FFFF);
    assert_eq!(running.value("size", &[]), 6);
    assert_eq!(running.call("copy", &[4, 1, 2]), done);
    assert_eq!(running.value("call", &[4, 5]), 4);
    assert_eq!(running.call("copy", &[5, 1, 2]), bounds);
    assert_eq!(running.call("init", &[0, 0, 2]), done);
    assert_eq!(running.value("call", &[0, 5]), 4);
    assert_eq!(
        running.call("init", &[0, 1, 2]),
        End::Trap(Trap::ElementSegmentOutOfBounds)
    );
}

/// Two instances whose functions call each other through a table.
#[test]
fn calls_between_instances() {
    let mut first = Builder::new();
    first.memory(1, 1);
    first.function("peek", &[I32], &[I32], &[], &[0x20, 0, 0x28, 2, 0]);
    let mut running = first.instance();
    let mut second = Builder::new();
    second.import_function("peek", &[I32], &[I32]);
    second.memory(1, 1);
    second
        .data
        .push([&[0][..], &i32c(0), &[0x0B, 1, 42]].concat());
    // The memory of the caller is the current one before and after the call.
    let body = [
        0x41, 0, 0x28, 2, 0, 0x41, 0, 0x10, 0, 0x6A, 0x41, 0, 0x28, 2, 0, 0x6A,
    ];
    second.function("run", &[], &[I32], &[], &body);
    let peek = running.function("peek");
    let module = second.module();
    let instance = running
        .store
        .instantiate(&module, &[Entity::Reference(peek)])
        .expect("an instance");
    let export = &module.exports()[1];
    let Some(Entity::Reference(run)) = running.store.export(instance, export) else {
        panic!("no function");
    };
    assert_eq!(running.call_function(run, &[]), End::Values(vec![84]));
}

#[test]
fn host_functions_call_back() {
    let mut builder = Builder::new();
    builder.import_function("twice", &[I32], &[I32]);
    builder.function(
        "run",
        &[I32],
        &[I32],
        &[],
        &[0x20, 0, 0x10, 0, 0x20, 0, 0x6A],
    );
    builder.function("triple", &[I32], &[I32], &[], &[0x20, 0, 0x41, 3, 0x6C]);
    let mut running = Running::new(
        &builder.module(),
        &[|running, arguments| {
            let triple = running.value("triple", &[arguments[0]]);
            Ok(vec![triple * 2])
        }],
    );
    assert_eq!(running.value("run", &[5]), 35);
    // A function of the host that is exported again and called directly.
    let host = Reference::HostFunction(0);
    assert_eq!(running.call_function(host, &[4]), End::Values(vec![24]));
}

#[test]
fn tail_calls_use_no_stack() {
    let mut builder = Builder::new();
    // count(n, acc) = n ? count(n - 1, acc + 2) : acc
    let body = [
        0x20, 0, 0x45, 0x04, VOID, 0x20, 1, 0x0F, 0x0B, 0x20, 0, 0x41, 1, 0x6B, 0x20, 1, 0x41, 2,
        0x6A, 0x12, 0,
    ];
    builder.function("count", &[I32, I32], &[I32], &[], &body);
    let mut running = builder.instance();
    assert_eq!(running.value("count", &[1_000_000, 0]), 2_000_000);
}

#[test]
fn deep_recursion_traps() {
    let mut builder = Builder::new();
    builder.function("f", &[], &[], &[], &[0x10, 0]);
    // 50,000 locals: the value stack ends before the frames do.
    let ty = builder.ty(&[], &[]);
    let locals = [&[1][..], &u(50_000), &[I64]].concat();
    builder.function_with("wide", ty, &locals, &[0x10, 1]);
    let mut running = builder.instance();
    for name in ["f", "wide"] {
        assert_eq!(
            running.call(name, &[]),
            End::Trap(Trap::StackOverflow),
            "{name}"
        );
    }
    // The store works after it.
    assert_eq!(running.call("f", &[]), End::Trap(Trap::StackOverflow));
}

#[test]
fn endless_code_polls() {
    let mut builder = Builder::new();
    builder.import_function("nothing", &[], &[]);
    builder.memory(1, 1);
    builder.function("loop", &[], &[], &[], &[0x03, VOID, 0x0C, 0, 0x0B]);
    let host = [0x03, VOID, 0x10, 0, 0x0C, 0, 0x0B];
    builder.function("host", &[], &[], &[], &host);
    let fill = [
        &[0x03, VOID, 0x41, 0, 0x41, 0][..],
        &i32c(65_536),
        &[0xFC, 11, 0, 0x0C, 0, 0x0B],
    ]
    .concat();
    builder.function("fill", &[], &[], &[], &fill);
    let throws = [0x03, VOID, 0x06, VOID, 0x08, 0, 0x19, 0x0B, 0x0C, 0, 0x0B];
    let ty = builder.ty(&[], &[]);
    builder.tags.push([&[0][..], &u(u64::from(ty))].concat());
    builder.function("throws", &[], &[], &[], &throws);
    for name in ["loop", "host", "fill", "throws"] {
        let mut running = Running::new(&builder.module(), &[|_, _| Ok(vec![])]);
        running.max_polls = 3;
        assert_eq!(running.call(name, &[]), End::Values(vec![]), "{name}");
        assert_eq!(running.polls, 4);
    }
}

/// A module with a tag `(i32 i64)` and a function that throws it for an
/// argument that is not zero.
fn throwing() -> Builder {
    let mut builder = Builder::new();
    let ty = builder.ty(&[I32, I64], &[]);
    builder.tags.push([&[0][..], &u(u64::from(ty))].concat());
    let empty = builder.ty(&[], &[]);
    builder.tags.push([&[0][..], &u(u64::from(empty))].concat());
    let body = [0x20, 0, 0x04, VOID, 0x20, 0, 0x42, 7, 0x08, 0, 0x0B];
    builder.function("throw", &[I32], &[], &[], &body);
    builder
}

#[test]
fn exceptions() {
    let mut builder = throwing();
    // block (result i32 i64) { try_table (catch 0 0) { throw(x); return 0 } }
    let pair = builder.ty(&[], &[I32, I64]);
    let body = [
        &[0x02][..],
        &s(i64::from(pair)),
        &[
            0x1F, VOID, 1, 0, 0, 0, 0x20, 0, 0x10, 0, 0x41, 0, 0x0F, 0x0B, 0x00, 0x0B,
        ],
        &[0xA7, 0x6A],
    ]
    .concat();
    builder.function("table", &[I32], &[I32], &[], &body);
    // try { throw(x); 1 } catch 1 { 2 } catch 0 { (i32 i64) -> i32 }
    let body = [
        0x06, I32, 0x20, 0, 0x10, 0, 0x41, 1, 0x07, 1, 0x41, 2, 0x07, 0, 0xA7, 0x6A, 0x0B,
    ];
    builder.function("legacy", &[I32], &[I32], &[], &body);
    // try { try { throw(x) } catch_all { rethrow 0 } } catch_all { local = 5 }
    let body = [
        0x06, VOID, 0x06, VOID, 0x20, 0, 0x10, 0, 0x19, 0x09, 0, 0x0B, 0x19, 0x41, 5, 0x21, 1,
        0x0B, 0x20, 1,
    ];
    builder.function("rethrow", &[I32], &[I32], &[I32], &body);
    // The inner handler of the outer try is passed by `delegate`.
    let body = [
        0x06, I32, 0x06, I32, 0x06, I32, 0x20, 0, 0x10, 0, 0x41, 1, 0x18, 1, 0x19, 0x41, 2, 0x0B,
        0x19, 0x41, 3, 0x0B,
    ];
    builder.function("delegate", &[I32], &[I32], &[], &body);
    // catch_all_ref to the end of the function gives the exception.
    let mut running = builder.instance();
    assert_eq!(running.value("table", &[5]), 12);
    assert_eq!(running.value("table", &[0]), 0);
    assert_eq!(running.value("legacy", &[5]), 12);
    assert_eq!(running.value("legacy", &[0]), 1);
    assert_eq!(running.value("rethrow", &[5]), 5);
    assert_eq!(running.value("rethrow", &[0]), 0);
    assert_eq!(running.value("delegate", &[5]), 3);
    assert_eq!(running.value("delegate", &[0]), 1);
    assert!(matches!(running.call("throw", &[5]), End::Exception(_, values) if values == [5, 7]));
}

/// A trap is not an exception: `catch_all` does not catch it.
#[test]
fn traps_pass_the_handlers() {
    let mut builder = Builder::new();
    builder.function("f", &[], &[], &[], &[0x06, VOID, 0x00, 0x19, 0x0B]);
    let mut running = builder.instance();
    assert_eq!(running.call("f", &[]), End::Trap(Trap::Unreachable));
}

/// An exception that a function of the host throws.
#[test]
fn host_exceptions() {
    let mut builder = Builder::new();
    builder.import_function("throws", &[], &[]);
    let body = [0x06, I32, 0x10, 0, 0x41, 1, 0x19, 0x41, 2, 0x0B];
    builder.function("catch", &[], &[I32], &[], &body);
    builder.function("pass", &[], &[], &[], &[0x10, 0]);
    let mut running = Running::new(
        &builder.module(),
        &[|running, _| {
            let tag = running.store.js_tag();
            Err(running.store.new_exception(tag, &[77]).expect("room"))
        }],
    );
    assert_eq!(running.value("catch", &[]), 2);
    assert!(matches!(running.call("pass", &[]), End::Exception(_, values) if values == [77]));
}

#[test]
fn vectors() {
    let mut builder = Builder::new();
    builder.memory(1, 1);
    // splat(a) + splat(b), stored and read back by lanes; a vector local.
    let body = [
        &[0x20, 0, 0xFD, 17, 0x20, 1, 0xFD, 17, 0xFD][..],
        &u(174),
        &[
            0x21, 2, 0x41, 0, 0x20, 2, 0xFD, 11, 4, 3, 0x41, 7, 0x28, 0, 0,
        ],
        &[0x20, 2, 0xFD, 27, 3, 0x6A],
    ]
    .concat();
    builder.function("add", &[I32, I32], &[I32], &[V128], &body);
    builder.function("pass", &[V128, I32], &[V128], &[], &[0x20, 0]);
    let mut running = builder.instance();
    assert_eq!(running.value("add", &[3, 4]), 14);
    assert_eq!(running.call("pass", &[1, 2, 3]), End::Values(vec![1, 2]));
}

#[test]
fn globals_and_start() {
    let mut builder = Builder::new();
    builder
        .globals
        .push([&[I32, 1][..], &i32c(5), &[0x0B]].concat());
    // An extended constant expression.
    builder
        .globals
        .push([I64, 0, 0x42, 3, 0x42, 4, 0x7E, 0x0B].to_vec());
    let start = builder.function("start", &[], &[], &[], &[0x23, 0, 0x41, 1, 0x6A, 0x24, 0]);
    builder.function("get", &[], &[I64], &[], &[0x23, 0, 0xAC, 0x23, 1, 0x7C]);
    builder.start = Some(start);
    let mut running = builder.instance();
    assert_eq!(running.value("get", &[]), 17);
    let start = running
        .store
        .start_function(running.instance)
        .expect("a start function");
    assert_eq!(running.call_function(start, &[]), End::Values(vec![]));
    assert_eq!(running.value("get", &[]), 18);
}

/// The collector frees what nothing reaches, and keeps the references in
/// tables, globals and the running code.
#[test]
fn collection() {
    let mut builder = Builder::new();
    builder.memory(1, 1);
    builder.tables.push(vec![EXTERNREF, 0, 2]);
    builder.function("set", &[EXTERNREF], &[], &[], &[0x41, 0, 0x20, 0, 0x26, 0]);
    let mut running = builder.instance();
    let kept = running.store.new_extern();
    let lost = running.store.new_extern();
    let slot = Reference::Extern(kept).slot();
    assert_eq!(running.call("set", &[slot]), End::Values(vec![]));
    assert_eq!(running.store.counts(), [1, 1, 2]);
    let mut reached = Vec::new();
    running
        .store
        .begin_marking(&mut |entity| reached.push(entity));
    running
        .store
        .mark(Entity::Instance(running.instance), &mut |entity| {
            reached.push(entity);
        });
    assert!(reached.contains(&Entity::Reference(Reference::Extern(kept))));
    let mut freed = Vec::new();
    running.store.sweep(&mut |entity| freed.push(entity));
    assert_eq!(freed, [Entity::Reference(Reference::Extern(lost))]);
    // Nothing reaches the instance now.
    running.store.begin_marking(&mut |_| {});
    running.store.sweep(&mut |_| {});
    assert_eq!(running.store.counts(), [0, 0, 0]);
}
