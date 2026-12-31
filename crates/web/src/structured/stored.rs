//! Records as bytes, for the databases of `IndexedDB` (ADR 0169 section 3): the format that
//! goes to the disk, and what a database needs of a record without a JavaScript heap. That
//! is the value at a key path (<https://w3c.github.io/IndexedDB/#key-path-construct>), the
//! key that a value gives, and the change that puts a generated key into a record.
//!
//! The format: [`VERSION`], the root, the number of items, the items. Numbers are little
//! endian; a string has one byte per unit if all units fit. The bytes of a blob are no part
//! of it, but a part of the [`StoredValue`], which shares them with the `Blob` objects.
//! The reader accepts any bytes: a file can be damaged. It makes no more of a record than
//! its bytes pay for.

use std::borrow::Cow;
use std::sync::Arc;

use swb_idb::{Key as DbKey, KeyPath, KeyWriter, StoredValue, ValueOps};

use super::{ErrorKind, Item, Key, Serialized, Val};
use crate::file_api::{BlobBytes, BlobData, EngineFile, FileInfo};

/// The version of the format.
const VERSION: u8 = 1;

/// The most bytes of one key. A key of arrays that are members of each other more than once
/// grows with each level.
pub(crate) const MAX_KEY: usize = 16 << 20;

/// The most bytes of the keys that one value gives to indexes.
const MAX_KEYS: usize = 64 << 20;

/// The names of the element types ([`Item::View`]) by their number in the format; 0 is a
/// `DataView`.
const ELEMENTS: [&str; 12] = [
    "Int8",
    "Uint8",
    "Uint8Clamped",
    "Int16",
    "Uint16",
    "Int32",
    "Uint32",
    "BigInt64",
    "BigUint64",
    "Float16",
    "Float32",
    "Float64",
];

const ERRORS: [ErrorKind; 7] = [
    ErrorKind::Error,
    ErrorKind::Eval,
    ErrorKind::Range,
    ErrorKind::Reference,
    ErrorKind::Syntax,
    ErrorKind::Type,
    ErrorKind::Uri,
];

/// An array while its key is written: its length, its properties, and the member that comes
/// next.
type OpenArray<'a> = (u32, &'a [(Key, Val)], usize);

// ----- Writing -----

#[derive(Default)]
struct Writer {
    out: Vec<u8>,
    parts: Vec<Arc<Vec<u8>>>,
}

impl Writer {
    fn count(&mut self, count: usize) {
        // A record holds less than 2^29 bytes (`MAX_BYTES`) and 2^22 items.
        let count = u32::try_from(count).unwrap_or(u32::MAX);
        self.out.extend_from_slice(&count.to_le_bytes());
    }

    fn float(&mut self, value: f64) {
        self.out.extend_from_slice(&value.to_bits().to_le_bytes());
    }

    fn long(&mut self, value: u64) {
        self.out.extend_from_slice(&value.to_le_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.count(bytes.len());
        self.out.extend_from_slice(bytes);
    }

    fn units(&mut self, units: &[u16]) {
        let narrow = units.iter().all(|&unit| unit < 0x100);
        self.out.push(u8::from(!narrow));
        self.count(units.len());
        if narrow {
            self.out.extend(units.iter().map(|&unit| unit as u8));
        } else {
            self.out
                .extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        }
    }

    fn option<T>(&mut self, value: Option<T>, write: impl FnOnce(&mut Writer, T)) {
        self.out.push(u8::from(value.is_some()));
        if let Some(value) = value {
            write(self, value);
        }
    }

    fn val(&mut self, val: &Val) {
        match val {
            Val::Undefined => self.out.push(0),
            Val::Null => self.out.push(1),
            Val::Bool(value) => self.out.push(2 + u8::from(*value)),
            Val::Number(value) => {
                self.out.push(4);
                self.float(*value);
            }
            Val::BigInt { negative, limbs } => {
                self.out.push(5 + u8::from(*negative));
                self.count(limbs.len());
                for &limb in limbs {
                    self.long(limb);
                }
            }
            Val::String(units) => {
                self.out.push(7);
                self.units(units);
            }
            Val::Ref(index) => {
                self.out.push(8);
                self.count(*index as usize);
            }
        }
    }

    fn props(&mut self, props: &[(Key, Val)]) {
        self.count(props.len());
        for (key, val) in props {
            match key {
                Key::Index(index) => {
                    self.out.push(2);
                    self.count(*index as usize);
                }
                // 0 and 1 are the width of the units.
                Key::Name(units) => self.units(units),
            }
            self.val(val);
        }
    }

    fn item(&mut self, item: &Item) {
        match item {
            Item::Object(props) => {
                self.out.push(0);
                self.props(props);
            }
            Item::Array { length, props } => {
                self.out.push(1);
                self.count(*length as usize);
                self.props(props);
            }
            Item::Date(time) => {
                self.out.push(2);
                self.float(*time);
            }
            Item::RegExp { source, flags } => {
                self.out.push(3);
                self.units(source);
                self.bytes(flags.as_bytes());
            }
            Item::Map(entries) => {
                self.out.push(4);
                self.count(entries.len());
                for (key, val) in entries {
                    self.val(key);
                    self.val(val);
                }
            }
            Item::Set(values) => {
                self.out.push(5);
                self.count(values.len());
                for val in values {
                    self.val(val);
                }
            }
            Item::Buffer {
                bytes,
                max_byte_length,
            } => {
                self.out.push(6);
                self.option(*max_byte_length, |w, max| w.long(max as u64));
                self.bytes(bytes);
            }
            Item::View {
                element,
                buffer,
                byte_offset,
                byte_length,
            } => {
                self.out.push(7);
                self.view(*element, *buffer, *byte_offset, *byte_length);
            }
            Item::Error {
                kind,
                message,
                stack,
                cause,
            } => {
                self.out.push(8);
                let number = ERRORS.iter().position(|k| k == kind);
                self.out.push(number.unwrap_or(0) as u8);
                self.option(message.as_deref(), Writer::units);
                self.option(stack.as_deref(), Writer::units);
                self.option(cause.as_ref(), Writer::val);
            }
            Item::Wrapper(val) => {
                self.out.push(9);
                self.val(val);
            }
            Item::DomException { name, message } => {
                self.out.push(10);
                self.bytes(name.as_bytes());
                self.bytes(message.as_bytes());
            }
            Item::ImageData {
                width,
                height,
                display_p3,
                bytes,
            } => {
                self.out.push(11);
                self.count(*width as usize);
                self.count(*height as usize);
                self.out.push(u8::from(*display_p3));
                self.bytes(bytes);
            }
            Item::Blob(data) => {
                self.out.push(12);
                self.blob(data);
            }
            // A record of a database has no transfer list, no modules and
            // no bitmaps (`serialize_for_storage`).
            Item::Port(_) | Item::Module(_) | Item::Bitmap(_) | Item::Offscreen(_) => {
                self.out.push(0);
                self.count(0);
            }
        }
    }

    fn view(&mut self, element: Option<&str>, buffer: u32, offset: usize, length: Option<usize>) {
        let number = element.and_then(|name| ELEMENTS.iter().position(|e| *e == name));
        self.out.push(number.map_or(0, |number| number as u8 + 1));
        self.count(buffer as usize);
        self.long(offset as u64);
        self.option(length, |w, length| w.long(length as u64));
    }

    fn blob(&mut self, data: &BlobData) {
        self.count(self.parts.len());
        self.parts.push(data.bytes.shared());
        self.bytes(data.kind.as_bytes());
        self.option(data.file.as_ref(), |w, file| {
            w.bytes(file.name.as_bytes());
            w.long(file.last_modified.cast_unsigned());
        });
    }
}

// ----- Reading -----

struct Reader<'a> {
    rest: &'a [u8],
    parts: &'a [Arc<Vec<u8>>],
    /// The bytes of strings and buffers, and the properties and entries, as
    /// [`Serialized`] counts them.
    bytes: usize,
    slots: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.rest.split_at_checked(count)?;
        self.rest = rest;
        Some(head)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    fn number(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    /// A number of things of at least `size` bytes, all of which must still come.
    fn count(&mut self, size: usize) -> Option<usize> {
        let count = self.number()? as usize;
        (count.checked_mul(size)? <= self.rest.len()).then_some(count)
    }

    fn long(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn size(&mut self) -> Option<usize> {
        usize::try_from(self.long()?).ok()
    }

    fn float(&mut self) -> Option<f64> {
        Some(f64::from_bits(self.long()?))
    }

    fn buffer(&mut self) -> Option<Vec<u8>> {
        let count = self.count(1)?;
        self.bytes += count;
        Some(self.take(count)?.to_vec())
    }

    fn text(&mut self) -> Option<String> {
        String::from_utf8(self.buffer()?).ok()
    }

    fn units(&mut self) -> Option<Vec<u16>> {
        let wide = self.byte()?;
        self.units_of(wide)
    }

    fn units_of(&mut self, wide: u8) -> Option<Vec<u16>> {
        let size = match wide {
            0 => 1,
            1 => 2,
            _ => return None,
        };
        let count = self.count(size)?;
        self.bytes += count * 2;
        let bytes = self.take(count * size)?;
        Some(if size == 1 {
            bytes.iter().map(|&byte| u16::from(byte)).collect()
        } else {
            let (pairs, _) = bytes.as_chunks::<2>();
            pairs.iter().map(|&pair| u16::from_le_bytes(pair)).collect()
        })
    }

    /// A part that may be missing: the outer `None` is for damaged bytes.
    #[expect(clippy::option_option, reason = "damaged is not the same as missing")]
    fn option<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<Option<T>> {
        match self.byte()? {
            0 => Some(None),
            1 => read(self).map(Some),
            _ => None,
        }
    }

    fn val(&mut self) -> Option<Val> {
        Some(match self.byte()? {
            0 => Val::Undefined,
            1 => Val::Null,
            2 => Val::Bool(false),
            3 => Val::Bool(true),
            4 => Val::Number(self.float()?),
            tag @ (5 | 6) => {
                let count = self.count(8)?;
                self.bytes += count * 8;
                Val::BigInt {
                    negative: tag == 6,
                    limbs: (0..count).map(|_| self.long()).collect::<Option<_>>()?,
                }
            }
            7 => Val::String(self.units()?),
            8 => Val::Ref(self.number()?),
            _ => return None,
        })
    }

    fn props(&mut self) -> Option<Vec<(Key, Val)>> {
        let count = self.count(6)?;
        self.slots += count;
        let mut props = Vec::with_capacity(count);
        for _ in 0..count {
            let key = match self.byte()? {
                2 => Key::Index(self.number()?),
                wide => Key::Name(self.units_of(wide)?),
            };
            props.push((key, self.val()?));
        }
        Some(props)
    }

    fn item(&mut self) -> Option<Item> {
        Some(match self.byte()? {
            0 => Item::Object(self.props()?),
            1 => Item::Array {
                length: self.number()?,
                props: self.props()?,
            },
            2 => Item::Date(self.float()?),
            3 => Item::RegExp {
                source: self.units()?,
                flags: self.text()?,
            },
            4 => {
                let count = self.count(2)?;
                self.slots += count;
                Item::Map(
                    (0..count)
                        .map(|_| Some((self.val()?, self.val()?)))
                        .collect::<Option<_>>()?,
                )
            }
            5 => {
                let count = self.count(1)?;
                self.slots += count;
                Item::Set((0..count).map(|_| self.val()).collect::<Option<_>>()?)
            }
            6 => Item::Buffer {
                max_byte_length: self.option(Self::size)?,
                bytes: self.buffer()?,
            },
            7 => Item::View {
                element: match self.byte()? {
                    0 => None,
                    number => Some(ELEMENTS.get(usize::from(number) - 1)?),
                },
                buffer: self.number()?,
                byte_offset: self.size()?,
                byte_length: self.option(Self::size)?,
            },
            8 => Item::Error {
                kind: *ERRORS.get(usize::from(self.byte()?))?,
                message: self.option(Self::units)?,
                stack: self.option(Self::units)?,
                cause: self.option(Self::val)?,
            },
            9 => Item::Wrapper(self.val()?),
            10 => Item::DomException {
                name: self.text()?,
                message: self.text()?,
            },
            11 => Item::ImageData {
                width: self.number()?,
                height: self.number()?,
                display_p3: self.byte()? != 0,
                bytes: self.buffer()?,
            },
            12 => {
                let part = self.parts.get(self.number()? as usize)?;
                Item::Blob(Box::new(BlobData {
                    bytes: BlobBytes::from_shared(Arc::clone(part)),
                    kind: self.text()?,
                    file: self.option(|r| {
                        Some(FileInfo {
                            name: r.text()?,
                            last_modified: r.long()?.cast_signed(),
                            chosen: EngineFile::default(),
                        })
                    })?,
                }))
            }
            _ => return None,
        })
    }
}

impl Serialized {
    /// The record as a value of a database.
    pub(crate) fn to_stored(&self) -> StoredValue {
        let mut writer = Writer::default();
        writer.out.push(VERSION);
        writer.val(&self.root);
        writer.count(self.items.len());
        for item in &self.items {
            writer.item(item);
        }
        writer.out.shrink_to_fit();
        StoredValue {
            bytes: writer.out,
            parts: writer.parts,
        }
    }

    /// The record of a value of a database; `None` if the value is damaged.
    pub(crate) fn from_stored(value: &StoredValue) -> Option<Serialized> {
        let mut reader = Reader {
            rest: &value.bytes,
            parts: &value.parts,
            bytes: 0,
            slots: 0,
        };
        if reader.byte()? != VERSION {
            return None;
        }
        let root = reader.val()?;
        let count = reader.count(3)?;
        let items = (0..count)
            .map(|_| reader.item())
            .collect::<Option<Vec<_>>>()?;
        reader.rest.is_empty().then_some(Serialized {
            items,
            root,
            bytes: reader.bytes,
            slots: reader.slots,
            ports: Vec::new(),
        })
    }

    fn item_of(&self, val: &Val) -> Option<&Item> {
        match val {
            Val::Ref(index) => self.items.get(*index as usize),
            _ => None,
        }
    }

    /// "Evaluate a key path on a value" for one path
    /// (<https://w3c.github.io/IndexedDB/#evaluate-a-key-path-on-a-value>).
    fn at_path(&self, path: &[u16]) -> Option<Cow<'_, Val>> {
        let mut at = Cow::Borrowed(&self.root);
        if path.is_empty() {
            return Some(at);
        }
        for name in path.split(|&unit| unit == u16::from(b'.')) {
            at = self.member(&at, name)?;
        }
        Some(at)
    }

    /// The member `name` of `val` on a key path.
    fn member<'a>(&'a self, val: &Val, name: &[u16]) -> Option<Cow<'a, Val>> {
        let is = |text: &str| text.encode_utf16().eq(name.iter().copied());
        let number = |number: f64| Some(Cow::Owned(Val::Number(number)));
        let text = |text: &str| Some(Cow::Owned(Val::String(text.encode_utf16().collect())));
        if let Val::String(units) = val {
            return is("length").then_some(units.len() as f64).and_then(number);
        }
        match self.item_of(val)? {
            Item::Array { length, .. } if is("length") => number(f64::from(*length)),
            Item::Object(props) | Item::Array { props, .. } => props
                .iter()
                .find(|(key, _)| matches!(key, Key::Name(units) if units == name))
                .map(|(_, val)| Cow::Borrowed(val)),
            Item::Blob(data) => match &data.file {
                _ if is("size") => number(data.bytes.len() as f64),
                _ if is("type") => text(&data.kind),
                Some(file) if is("name") => text(&file.name),
                Some(file) if is("lastModified") => number(file.last_modified as f64),
                _ => None,
            },
            _ => None,
        }
    }

    /// "Convert a value to a key" (<https://w3c.github.io/IndexedDB/#convert-value-to-key>)
    /// for a value of the record; `None` for an invalid key. A key takes its bytes from
    /// `room`.
    fn key_of(&self, val: &Val, room: &mut usize) -> Option<DbKey> {
        let mut writer = KeyWriter::default();
        self.write_key(&mut writer, val, room)?;
        writer.finish()
    }

    /// [`Serialized::key_of`] into `writer`.
    fn write_key(&self, writer: &mut KeyWriter, val: &Val, room: &mut usize) -> Option<()> {
        let before = writer.len();
        // The arrays that are open.
        let mut open: Vec<OpenArray<'_>> = Vec::new();
        let mut next = Some(val);
        loop {
            if let Some(val) = next.take() {
                match val {
                    Val::Number(number) => writer.number(*number).then_some(())?,
                    Val::String(units) => writer.string(units),
                    _ => match self.item_of(val)? {
                        Item::Date(time) => writer.date(*time).then_some(())?,
                        Item::Buffer { bytes, .. } => writer.binary(bytes),
                        Item::View {
                            buffer,
                            byte_offset,
                            byte_length,
                            ..
                        } => writer.binary(self.view_bytes(*buffer, *byte_offset, *byte_length)?),
                        Item::Array { length, props } => {
                            // A cycle ends at the most levels of a key.
                            writer.start_array().then_some(())?;
                            open.push((*length, props, 0));
                        }
                        _ => return None,
                    },
                }
                if writer.len() - before > (*room).min(MAX_KEY) {
                    return None;
                }
            }
            let Some((length, props, at)) = open.last_mut() else {
                break;
            };
            if *at == *length as usize {
                writer.end_array();
                open.pop();
                continue;
            }
            // The members come first, in their order: another key is a hole.
            let (key, val) = props.get(*at)?;
            if *key != Key::Index(u32::try_from(*at).ok()?) {
                return None;
            }
            *at += 1;
            next = Some(val);
        }
        *room -= (writer.len() - before).min(*room);
        Some(())
    }

    fn view_bytes(&self, buffer: u32, offset: usize, length: Option<usize>) -> Option<&[u8]> {
        let Item::Buffer { bytes, .. } = self.items.get(buffer as usize)? else {
            return None;
        };
        let end = match length {
            Some(length) => offset.checked_add(length)?,
            None => bytes.len(),
        };
        bytes.get(offset..end)
    }

    /// "Extract a key from a value using a key path"
    /// (<https://w3c.github.io/IndexedDB/#extract-a-key-from-a-value-using-a-key-path>).
    pub(crate) fn key_at(&self, path: &KeyPath) -> KeyAt {
        let mut room = MAX_KEY;
        self.key_at_with(path, &mut room)
    }

    fn key_at_with(&self, path: &KeyPath, room: &mut usize) -> KeyAt {
        match path {
            KeyPath::One(path) => match self.at_path(path) {
                Some(val) => match self.key_of(&val, room) {
                    Some(key) => KeyAt::Key(key),
                    None => KeyAt::Invalid,
                },
                None => KeyAt::Nothing,
            },
            KeyPath::Many(paths) => {
                let mut vals = Vec::with_capacity(paths.len());
                for path in paths {
                    match self.at_path(path) {
                        Some(val) => vals.push(val),
                        None => return KeyAt::Nothing,
                    }
                }
                // The list is an array that the record does not have.
                let mut writer = KeyWriter::default();
                if !writer.start_array() {
                    return KeyAt::Invalid;
                }
                for val in vals {
                    if self.write_key(&mut writer, &val, room).is_none() {
                        return KeyAt::Invalid;
                    }
                }
                writer.end_array();
                writer.finish().map_or(KeyAt::Invalid, KeyAt::Key)
            }
        }
    }

    /// The keys of the value for an index that takes each member of an array
    /// (<https://w3c.github.io/IndexedDB/#convert-value-to-multientry-key>). Members that are
    /// no keys do not count.
    fn member_keys(&self, path: &[u16], room: &mut usize) -> Vec<DbKey> {
        let Some(val) = self.at_path(path) else {
            return Vec::new();
        };
        let Some(Item::Array { props, .. }) = self.item_of(&val) else {
            return self.key_of(&val, room).into_iter().collect();
        };
        let mut keys: Vec<DbKey> = props
            .iter()
            .take_while(|(key, _)| matches!(key, Key::Index(_)))
            .filter_map(|(_, val)| self.key_of(val, room))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// The object at the end of `path` that a key goes into, as an item, with the names of
    /// the objects to make below it. `None` if there is no place ("check that a key could
    /// be injected into a value",
    /// <https://w3c.github.io/IndexedDB/#check-that-a-key-could-be-injected-into-a-value>).
    fn place_for<'p>(&self, path: &'p [u16]) -> Option<(usize, Vec<&'p [u16]>)> {
        let mut names = path.split(|&unit| unit == u16::from(b'.')).peekable();
        let mut at = &self.root;
        loop {
            let Val::Ref(index) = at else {
                return None;
            };
            let index = *index as usize;
            let (Item::Object(props) | Item::Array { props, .. }) = self.items.get(index)? else {
                return None;
            };
            let name = names.peek().copied()?;
            let found = props
                .iter()
                .find(|(key, _)| matches!(key, Key::Name(units) if units == name));
            match found {
                Some((_, val)) => {
                    names.next();
                    if names.peek().is_none() {
                        // The value is there: a generated key does not come here.
                        return Some((index, vec![name]));
                    }
                    at = val;
                }
                None => return Some((index, names.collect())),
            }
        }
    }

    /// Whether a generated key fits into the value at `path`.
    pub(crate) fn takes_key_at(&self, path: &KeyPath) -> bool {
        matches!(path, KeyPath::One(path) if self.place_for(path).is_some())
    }

    /// "Inject a key into a value using a key path"
    /// (<https://w3c.github.io/IndexedDB/#inject-a-key-into-a-value-using-a-key-path>).
    fn put_key(&mut self, path: &[u16], key: f64) -> Option<()> {
        let (mut index, names) = self.place_for(path)?;
        let count = names.len();
        for (at, name) in names.into_iter().enumerate() {
            let val = if at + 1 == count {
                Val::Number(key)
            } else {
                let made = u32::try_from(self.items.len()).ok()?;
                self.items.push(Item::Object(Vec::new()));
                Val::Ref(made)
            };
            let next = self.items.len() - 1;
            let (Item::Object(props) | Item::Array { props, .. }) = self.items.get_mut(index)?
            else {
                return None;
            };
            match props
                .iter_mut()
                .find(|(key, _)| matches!(key, Key::Name(units) if units == name))
            {
                Some((_, old)) => *old = val,
                None => props.push((Key::Name(name.to_vec()), val)),
            }
            index = next;
        }
        Some(())
    }
}

/// What a value has at a key path.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum KeyAt {
    Key(DbKey),
    /// A value that is no key.
    Invalid,
    /// No value ("failure").
    Nothing,
}

/// The records of swb for the databases.
#[derive(Debug)]
pub(crate) struct RecordOps;

impl ValueOps for RecordOps {
    fn index_keys(&self, value: &StoredValue, indexes: &[(&KeyPath, bool)]) -> Vec<Vec<DbKey>> {
        let Some(record) = Serialized::from_stored(value) else {
            return vec![Vec::new(); indexes.len()];
        };
        let mut room = MAX_KEYS;
        indexes
            .iter()
            .map(|(path, multi_entry)| match path {
                KeyPath::One(path) if *multi_entry => record.member_keys(path, &mut room),
                path => match record.key_at_with(path, &mut room) {
                    KeyAt::Key(key) => vec![key],
                    _ => Vec::new(),
                },
            })
            .collect()
    }

    fn with_key(&self, value: &StoredValue, path: &KeyPath, key: f64) -> Option<StoredValue> {
        let mut record = Serialized::from_stored(value)?;
        let KeyPath::One(path) = path else {
            return None;
        };
        record.put_key(path, key)?;
        Some(record.to_stored())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swb_idb::name;

    fn text(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn named(name: &str, val: Val) -> (Key, Val) {
        (Key::Name(text(name)), val)
    }

    fn record(items: Vec<Item>) -> Serialized {
        Serialized {
            items,
            root: Val::Ref(0),
            bytes: 0,
            slots: 0,
            ports: Vec::new(),
        }
    }

    fn one(path: &str) -> KeyPath {
        KeyPath::One(name(path))
    }

    /// A record with each kind of item.
    fn everything() -> Serialized {
        let blob = |file| {
            Item::Blob(Box::new(BlobData {
                bytes: BlobBytes::from_vec(vec![1, 2, 3]),
                kind: "a/b".to_owned(),
                file,
            }))
        };
        let mut items = vec![
            Item::Object(vec![
                named("u", Val::Undefined),
                (Key::Index(7), Val::Null),
                named("ž", Val::Bool(true)),
                named("s", Val::String(vec![0xD800, 65])),
            ]),
            Item::Array {
                length: 9,
                props: vec![(Key::Index(3), Val::Number(-0.0)), named("x", Val::Ref(0))],
            },
            Item::Date(f64::NAN),
            Item::RegExp {
                source: text("a+"),
                flags: "gi".to_owned(),
            },
            Item::Map(vec![(Val::Ref(4), Val::Bool(false))]),
            Item::Set(vec![Val::BigInt {
                negative: true,
                limbs: vec![1, u64::MAX],
            }]),
            Item::Buffer {
                bytes: vec![9, 8, 7],
                max_byte_length: Some(20),
            },
            Item::View {
                element: Some("Uint16"),
                buffer: 6,
                byte_offset: 1,
                byte_length: Some(2),
            },
            Item::View {
                element: None,
                buffer: 6,
                byte_offset: 1,
                byte_length: None,
            },
            Item::Wrapper(Val::Number(1.0)),
            Item::DomException {
                name: "AbortError".to_owned(),
                message: "ž".to_owned(),
            },
            Item::ImageData {
                width: 1,
                height: 1,
                display_p3: true,
                bytes: vec![1, 2, 3, 4],
            },
            blob(None),
            blob(Some(FileInfo {
                name: "ž.txt".to_owned(),
                last_modified: -5,
                chosen: EngineFile::default(),
            })),
        ];
        for kind in ERRORS {
            items.push(Item::Error {
                kind,
                message: Some(text("m")),
                stack: None,
                cause: Some(Val::Ref(1)),
            });
        }
        record(items)
    }

    #[test]
    fn a_record_comes_back() {
        let record = everything();
        let stored = record.to_stored();
        let back = Serialized::from_stored(&stored).expect("the record");
        assert_eq!(format!("{:?}", back.items), format!("{:?}", record.items));
        assert_eq!(back.root, record.root);
        assert!(back.bytes > 0 && back.slots > 0);
        assert_eq!(back.to_stored(), stored);
    }

    #[test]
    fn damaged_bytes_are_no_record() {
        let stored = everything().to_stored();
        for end in 0..stored.bytes.len() {
            let cut = StoredValue {
                bytes: stored.bytes[..end].to_vec(),
                parts: stored.parts.clone(),
            };
            assert_eq!(Serialized::from_stored(&cut), None, "{end}");
        }
        // Any other byte gives a record or none, and no panic.
        for at in 0..stored.bytes.len() {
            for flip in [1, 0x80, 0xFF] {
                let mut bytes = stored.bytes.clone();
                bytes[at] ^= flip;
                let value = StoredValue {
                    bytes,
                    parts: stored.parts.clone(),
                };
                if let Some(record) = Serialized::from_stored(&value) {
                    let _ = record.key_at(&one("s"));
                    let _ = record.key_at(&one(""));
                }
            }
        }
        // A count that the bytes cannot pay for.
        let value = StoredValue {
            bytes: [&[VERSION, 0][..], &u32::MAX.to_le_bytes()].concat(),
            parts: Vec::new(),
        };
        assert_eq!(Serialized::from_stored(&value), None);
    }

    #[test]
    fn keys_that_grow_with_each_level_end() {
        // [[..., ...], the same], 60 levels deep: 2^60 numbers.
        let array = |val: Val| Item::Array {
            length: 2,
            props: vec![(Key::Index(0), val.clone()), (Key::Index(1), val)],
        };
        let mut items: Vec<Item> = (1..60).map(|next| array(Val::Ref(next))).collect();
        items.push(array(Val::Number(1.0)));
        let record = record(items);
        assert_eq!(record.key_at(&one("")), KeyAt::Invalid);
        // And a cycle.
        let cycle = Serialized {
            items: vec![array(Val::Ref(0))],
            ..record
        };
        assert_eq!(cycle.key_at(&one("")), KeyAt::Invalid);
    }

    #[test]
    fn a_key_goes_into_new_and_old_objects() {
        let ops = RecordOps;
        let with = |record: &Serialized, path: &str| {
            let value = ops.with_key(&record.to_stored(), &one(path), 5.0)?;
            let back = Serialized::from_stored(&value)?;
            Some(back.key_at(&one(path)))
        };
        let five = KeyAt::Key(DbKey::number(5.0).expect("a key"));
        let empty = record(vec![Item::Object(Vec::new())]);
        assert_eq!(with(&empty, "a"), Some(five.clone()));
        assert_eq!(with(&empty, "a.b.c"), Some(five.clone()));
        let nested = record(vec![
            Item::Object(vec![named("a", Val::Ref(1)), named("n", Val::Null)]),
            Item::Object(vec![named("z", Val::Null)]),
        ]);
        assert_eq!(with(&nested, "a.b.c"), Some(five));
        assert_eq!(with(&nested, "n.b"), None);
        assert_eq!(with(&nested, "a.z.b"), None);
        assert!(nested.takes_key_at(&one("a.y")) && !nested.takes_key_at(&one("n.y")));
    }
}
