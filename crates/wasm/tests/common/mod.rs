//! A builder of modules for the tests, and a driver without scripts.

#![allow(dead_code, reason = "each test program uses a part")]

use std::sync::Arc;

use swb_wasm::{Budget, Entity, ImportType, Module, Outcome, Reference, Store, Trap, slots_of};

pub(crate) const I32: u8 = 0x7F;
pub(crate) const I64: u8 = 0x7E;
pub(crate) const F32: u8 = 0x7D;
pub(crate) const F64: u8 = 0x7C;
pub(crate) const V128: u8 = 0x7B;
pub(crate) const FUNCREF: u8 = 0x70;
pub(crate) const EXTERNREF: u8 = 0x6F;
pub(crate) const VOID: u8 = 0x40;

/// An unsigned LEB128 integer.
pub(crate) fn u(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// A signed LEB128 integer.
pub(crate) fn s(mut value: i64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        if (value == 0 && byte & 0x40 == 0) || (value == -1 && byte & 0x40 != 0) {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// `i32.const`.
pub(crate) fn i32c(value: i32) -> Vec<u8> {
    [vec![0x41], s(i64::from(value))].concat()
}

/// A list with its length.
pub(crate) fn list(items: &[Vec<u8>]) -> Vec<u8> {
    [u(items.len() as u64), items.concat()].concat()
}

pub(crate) fn name(text: &str) -> Vec<u8> {
    [u(text.len() as u64), text.as_bytes().to_vec()].concat()
}

/// The sections of a module.
#[derive(Default, Clone)]
pub(crate) struct Builder {
    pub(crate) types: Vec<Vec<u8>>,
    pub(crate) imports: Vec<Vec<u8>>,
    functions: Vec<Vec<u8>>,
    pub(crate) tables: Vec<Vec<u8>>,
    pub(crate) memories: Vec<Vec<u8>>,
    pub(crate) tags: Vec<Vec<u8>>,
    pub(crate) globals: Vec<Vec<u8>>,
    pub(crate) exports: Vec<Vec<u8>>,
    pub(crate) start: Option<u32>,
    pub(crate) elements: Vec<Vec<u8>>,
    pub(crate) data: Vec<Vec<u8>>,
    bodies: Vec<Vec<u8>>,
    imported_functions: u32,
}

/// Appends a section.
fn section(out: &mut Vec<u8>, id: u8, body: &[u8]) {
    out.push(id);
    out.extend(u(body.len() as u64));
    out.extend(body);
}

impl Builder {
    pub(crate) fn new() -> Builder {
        Builder::default()
    }

    /// The index of a type.
    pub(crate) fn ty(&mut self, params: &[u8], results: &[u8]) -> u32 {
        let ty = [
            vec![0x60],
            u(params.len() as u64),
            params.to_vec(),
            u(results.len() as u64),
            results.to_vec(),
        ]
        .concat();
        if let Some(index) = self.types.iter().position(|other| *other == ty) {
            return index as u32;
        }
        self.types.push(ty);
        self.types.len() as u32 - 1
    }

    pub(crate) fn import_function(&mut self, field: &str, params: &[u8], results: &[u8]) -> u32 {
        let ty = self.ty(params, results);
        self.imports
            .push([name("m"), name(field), vec![0], u(u64::from(ty))].concat());
        self.imported_functions += 1;
        self.imported_functions - 1
    }

    /// Adds a function that is exported with the name. `locals` are types.
    pub(crate) fn function(
        &mut self,
        export: &str,
        params: &[u8],
        results: &[u8],
        locals: &[u8],
        body: &[u8],
    ) -> u32 {
        let groups: Vec<Vec<u8>> = locals.iter().map(|&ty| vec![1, ty]).collect();
        let ty = self.ty(params, results);
        self.function_with(export, ty, &list(&groups), body)
    }

    /// Adds a function with the bytes of its locals.
    pub(crate) fn function_with(
        &mut self,
        export: &str,
        ty: u32,
        locals: &[u8],
        body: &[u8],
    ) -> u32 {
        let index = self.imported_functions + self.functions.len() as u32;
        self.functions.push(u(u64::from(ty)));
        let code = [locals, body, &[0x0B]].concat();
        self.bodies.push([u(code.len() as u64), code].concat());
        self.exports
            .push([name(export), vec![0], u(u64::from(index))].concat());
        index
    }

    pub(crate) fn memory(&mut self, min: u32, max: u32) {
        self.memories
            .push([vec![1], u(u64::from(min)), u(u64::from(max))].concat());
        self.exports.push([name("memory"), vec![2, 0]].concat());
    }

    pub(crate) fn build(&self) -> Vec<u8> {
        let mut out = b"\0asm\x01\0\0\0".to_vec();
        let start: Vec<Vec<u8>> = self
            .start
            .map(|start| u(u64::from(start)))
            .into_iter()
            .collect();
        let count = vec![u(self.data.len() as u64)];
        let data_count: &[Vec<u8>] = if self.data.is_empty() { &[] } else { &count };
        for (id, items) in [
            (1, &self.types[..]),
            (2, &self.imports),
            (3, &self.functions),
            (4, &self.tables),
            (5, &self.memories),
            (13, &self.tags),
            (6, &self.globals),
            (7, &self.exports),
            (8, &start),
            (9, &self.elements),
            (12, data_count),
            (10, &self.bodies),
            (11, &self.data),
        ] {
            if !items.is_empty() {
                let bare = id == 8 || id == 12;
                let body = if bare { items.concat() } else { list(items) };
                section(&mut out, id, &body);
            }
        }
        out
    }

    pub(crate) fn module(&self) -> Arc<Module> {
        Module::new(self.build()).unwrap_or_else(|error| panic!("{error}"))
    }

    /// The message of the error of the module.
    pub(crate) fn error(&self) -> String {
        match Module::new(self.build()) {
            Ok(_) => "valid".to_owned(),
            Err(error) => error.message,
        }
    }

    pub(crate) fn instance(&self) -> Running {
        Running::new(&self.module(), &[])
    }
}

/// How a call ended.
#[derive(Debug, PartialEq, Clone)]
pub(crate) enum End {
    Values(Vec<u64>),
    Trap(Trap),
    Exception(u32, Vec<u64>),
}

/// A function of the host in the tests: the results, or an exception.
pub(crate) type Host = fn(&mut Running, &[u64]) -> Result<Vec<u64>, u32>;

/// A store with one instance.
pub(crate) struct Running {
    pub(crate) store: Store,
    pub(crate) module: Arc<Module>,
    pub(crate) instance: u32,
    pub(crate) hosts: Vec<Host>,
    /// The looks at the clock so far, and the most.
    pub(crate) polls: usize,
    /// The steps that they named.
    pub(crate) steps: u64,
    pub(crate) max_polls: usize,
}

impl Running {
    /// Instantiates a module; the functions that it imports are `hosts`.
    pub(crate) fn new(module: &Arc<Module>, hosts: &[Host]) -> Running {
        Running::with_budget(module, hosts, Budget::new(1 << 30))
    }

    pub(crate) fn with_budget(module: &Arc<Module>, hosts: &[Host], budget: Budget) -> Running {
        let mut store = Store::new(budget);
        let mut imports = Vec::new();
        for import in module.imports() {
            match import.ty {
                ImportType::Function(ty) => {
                    let ty = module.ty(ty).expect("a type").clone();
                    let callee = store.new_extern();
                    imports.push(Entity::Reference(store.new_host_function(&ty, callee)));
                }
                ImportType::Memory(limits) => {
                    imports.push(Entity::Memory(store.new_memory(limits).expect("a memory")));
                }
                _ => panic!("an import that the tests do not have"),
            }
        }
        let instance = store
            .instantiate(module, &imports)
            .unwrap_or_else(|error| panic!("{error}"));
        Running {
            store,
            module: Arc::clone(module),
            instance,
            hosts: hosts.to_vec(),
            polls: 0,
            steps: 0,
            max_polls: 100_000,
        }
    }

    pub(crate) fn function(&self, field: &str) -> Reference {
        let export = self
            .module
            .exports()
            .iter()
            .find(|export| &*export.name == field)
            .expect("the export");
        match self.store.export(self.instance, export) {
            Some(Entity::Reference(function)) => function,
            _ => panic!("not a function"),
        }
    }

    pub(crate) fn call(&mut self, field: &str, arguments: &[u64]) -> End {
        let function = self.function(field);
        self.call_function(function, arguments)
    }

    pub(crate) fn call_function(&mut self, function: Reference, arguments: &[u64]) -> End {
        let mut activation = match self.store.begin(function, arguments) {
            Ok(activation) => activation,
            Err(trap) => return End::Trap(trap),
        };
        let mut outcome = self.store.run(&mut activation);
        let end = loop {
            outcome = match outcome {
                Outcome::Done => {
                    let ty = self.store.function_type(function).expect("a function");
                    let count = slots_of(&ty.results) as usize;
                    break End::Values(self.store.values(&activation, count).to_vec());
                }
                Outcome::Trap(trap) => break End::Trap(trap),
                Outcome::Exception(exception) => {
                    let (tag, values) = self.store.exception(exception).expect("an exception");
                    break End::Exception(tag, values.to_vec());
                }
                Outcome::Memory(_) => panic!("the bytes are here"),
                Outcome::Poll(steps) => {
                    self.polls += 1;
                    self.steps += steps;
                    if self.store.wants_collection() {
                        // As a host that holds nothing but the running code.
                        self.store.begin_marking(&mut |_| {});
                        self.store.sweep(&mut |_| {});
                    }
                    if self.polls > self.max_polls {
                        // Stopped, as by the watchdog of the scripts.
                        break End::Values(vec![]);
                    }
                    self.store.run(&mut activation)
                }
                Outcome::Host(host) => {
                    let ty = self.store.function_type(Reference::HostFunction(host));
                    let count = slots_of(&ty.expect("a type").params) as usize;
                    let arguments = self.store.values(&activation, count).to_vec();
                    let callee = self.store.host_callee(host).expect("a callee");
                    match self.hosts[callee as usize](self, &arguments) {
                        Ok(values) => {
                            self.store.set_values(&activation, &values);
                            self.store.run(&mut activation)
                        }
                        Err(exception) => self.store.throw(&mut activation, exception),
                    }
                }
            };
        };
        self.store.end(&activation);
        end
    }

    /// The only result of a call.
    pub(crate) fn value(&mut self, field: &str, arguments: &[u64]) -> u64 {
        match self.call(field, arguments) {
            End::Values(values) if values.len() == 1 => values[0],
            other => panic!("{field}: {other:?}"),
        }
    }
}
