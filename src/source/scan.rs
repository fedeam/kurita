//! The bytes of one answer, cut into the pieces a stream reads: a watch body into its lines, a
//! list page into its items and its own fields. Pure: bytes in, one piece out at a time, and never
//! more bytes held than one piece's cap, however the bytes are split into frames.

/// Appends `part` to `buf`, which holds at most `cap` bytes: the buffer doubles as it fills but
/// never past `cap`, as `live_reads::api::read_capped` grows its own. The caller checks the cap.
fn push(buf: &mut Vec<u8>, part: &[u8], cap: usize) {
    let len = buf.len() + part.len();
    if len > buf.capacity() {
        let grown = len.max(buf.capacity() * 2).min(cap);
        buf.reserve_exact(grown - buf.len());
    }
    buf.extend_from_slice(part);
}

/// A buffer kept for the next piece only while it is small: a stream that read one large piece
/// does not keep its buffer's capacity.
const KEPT_CAPACITY: usize = 64 << 10;

fn clear(buf: &mut Vec<u8>) {
    if buf.capacity() > KEPT_CAPACITY {
        *buf = Vec::new();
    } else {
        buf.clear();
    }
}

/// How deep `bytes` nest their arrays and objects, strings skipped, when their brackets balance:
/// `None` when a bracket closes more than is open, or one is left open. Not a validator: the JSON
/// reader checks what it builds.
pub(crate) fn nesting(bytes: &[u8]) -> Option<usize> {
    let (mut depth, mut deepest) = (0_usize, 0_usize);
    let (mut string, mut escape) = (false, false);
    for &byte in bytes {
        if string {
            if escape {
                escape = false;
            } else if byte == b'\\' {
                escape = true;
            } else if byte == b'"' {
                string = false;
            }
            continue;
        }
        match byte {
            b'"' => string = true,
            b'{' | b'[' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b'}' | b']' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    (depth == 0 && !string).then_some(deepest)
}

/// What a watch body's bytes ended, if anything.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LineEnd {
    /// The line is not over yet.
    Open,
    /// A whole line, without its newline, is in [`Lines::line`].
    Line,
    /// A line longer than the cap ended; none of it was kept.
    TooLarge,
}

/// The lines of a watch body: each one JSON object ending in a newline (the API server's watch
/// encoding), arriving in frames of any size.
#[derive(Debug)]
pub(crate) struct Lines {
    buf: Vec<u8>,
    /// In a line past the cap: its bytes are dropped up to its newline.
    skipping: bool,
    cap: usize,
}

impl Lines {
    pub(crate) fn new(cap: usize) -> Lines {
        Lines {
            buf: Vec::new(),
            skipping: false,
            cap,
        }
    }

    /// Reads `data` up to the end of the first line that ends in it: the bytes taken, and what
    /// they ended. A line over the cap is dropped as it arrives, never buffered.
    pub(crate) fn feed(&mut self, data: &[u8]) -> (usize, LineEnd) {
        let (part, taken, ends) = match data.iter().position(|b| *b == b'\n') {
            Some(at) => (&data[..at], at + 1, true),
            None => (data, data.len(), false),
        };
        if !self.skipping && self.buf.len() + part.len() > self.cap {
            clear(&mut self.buf);
            self.skipping = true;
        }
        if !self.skipping {
            push(&mut self.buf, part, self.cap);
        }
        match (ends, self.skipping) {
            (false, _) => (taken, LineEnd::Open),
            (true, true) => {
                self.skipping = false;
                (taken, LineEnd::TooLarge)
            }
            (true, false) => (taken, LineEnd::Line),
        }
    }

    /// The line [`LineEnd::Line`] reported; [`Lines::clear`] it once read.
    pub(crate) fn line(&self) -> &[u8] {
        &self.buf
    }

    /// Drops the line read.
    pub(crate) fn clear(&mut self) {
        clear(&mut self.buf);
    }

    /// Whether a line has begun and not ended: a body that ends here ends mid-line.
    pub(crate) fn partial(&self) -> bool {
        !self.buf.is_empty() || self.skipping
    }

    /// Back to the start of a new body.
    pub(crate) fn reset(&mut self) {
        clear(&mut self.buf);
        self.skipping = false;
    }

    /// The bytes held now: never more than the cap.
    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        self.buf.len()
    }
}

/// A field of the list itself, besides its items.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Field {
    Kind,
    ApiVersion,
    Metadata,
}

/// What a list page's bytes ended, if anything.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PageEnd {
    /// Nothing whole yet.
    Open,
    /// An item, whole, is in [`Page::piece`].
    Item,
    /// An item longer than the item cap ended; none of it was kept.
    ItemTooLarge,
    /// The value of one of the list's own fields is in [`Page::piece`].
    Field(Field),
    /// The list's closing brace: only whitespace may follow.
    Closed,
}

/// The page is not a JSON object of the shape a list has, or a field of it is over its cap.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Malformed;

/// Where a value read goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Slot {
    /// An item of `items`: kept up to the item cap, then dropped to its end.
    Item,
    /// One of the list's fields: kept up to the field cap, past which the page is malformed.
    Field(Field),
    /// Any other key's value: read past, nothing kept.
    Skip,
    /// The value of `items`: an array, or `null` for none.
    Items,
    /// `items` that is not an array: kept to be checked to be `null`.
    NoItems,
}

/// The structure of one JSON value being read past, byte by byte. Not a validator: the bytes kept
/// are checked by the JSON reader that builds them, and the bytes skipped are never used.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Scan {
    depth: u32,
    string: bool,
    escape: bool,
    /// A number, `true`, `false` or `null`: it ends before the first byte that is none of these.
    primitive: bool,
}

/// How one byte left a value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    /// The value goes on.
    Inside,
    /// The value ended with this byte.
    EndedWith,
    /// The value ended before this byte, which belongs to what follows.
    EndedBefore,
}

impl Scan {
    /// The scan of a value that begins with `first`.
    fn begin(first: u8) -> (Scan, Step) {
        let mut scan = Scan {
            depth: 0,
            string: false,
            escape: false,
            primitive: false,
        };
        match first {
            b'{' | b'[' => scan.depth = 1,
            b'"' => scan.string = true,
            _ => scan.primitive = true,
        }
        (scan, Step::Inside)
    }

    fn step(&mut self, byte: u8) -> Step {
        if self.primitive {
            return if matches!(byte, b',' | b'}' | b']') || byte.is_ascii_whitespace() {
                Step::EndedBefore
            } else {
                Step::Inside
            };
        }
        if self.string {
            if self.escape {
                self.escape = false;
            } else if byte == b'\\' {
                self.escape = true;
            } else if byte == b'"' {
                self.string = false;
                if self.depth == 0 {
                    return Step::EndedWith;
                }
            }
            return Step::Inside;
        }
        match byte {
            b'"' => self.string = true,
            b'{' | b'[' => self.depth = self.depth.saturating_add(1),
            b'}' | b']' => {
                self.depth -= 1;
                if self.depth == 0 {
                    return Step::EndedWith;
                }
            }
            _ => {}
        }
        Step::Inside
    }
}

/// Where the page's reader is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum At {
    /// Before the list's opening brace.
    Start,
    /// After `{`: a key or `}`.
    FirstKey,
    /// After `,`: a key.
    Key,
    /// In a key.
    InKey { escaped: bool },
    /// After a key: `:`.
    Colon,
    /// Before a value.
    Value(Slot),
    /// In a value.
    InValue(Slot, Scan),
    /// After the list's value: `,` or `}`.
    AfterValue,
    /// After `[` of `items`: an item or `]`.
    FirstItem,
    /// After `,` in `items`: an item.
    Item,
    /// After an item: `,` or `]`.
    AfterItem,
    /// After the list's closing brace.
    Closed,
}

/// The longest key the reader tells apart, `apiVersion`; a longer key is skipped.
const KEY_BYTES: usize = 10;

/// One list page, read byte by byte: each item and each of the list's own fields handed out
/// whole, one at a time, and every other key's value read past without being kept.
#[derive(Debug)]
pub(crate) struct Page {
    at: At,
    key: [u8; KEY_BYTES],
    key_len: usize,
    key_long: bool,
    items_seen: bool,
    buf: Vec<u8>,
    /// In an item past the item cap: dropped to its end.
    dropping: bool,
    item_cap: usize,
    field_cap: usize,
}

impl Page {
    pub(crate) fn new(item_cap: usize, field_cap: usize) -> Page {
        Page {
            at: At::Start,
            key: [0; KEY_BYTES],
            key_len: 0,
            key_long: false,
            items_seen: false,
            buf: Vec::new(),
            dropping: false,
            item_cap,
            field_cap,
        }
    }

    /// Back to the start of a new page.
    pub(crate) fn reset(&mut self) {
        *self = Page {
            buf: std::mem::take(&mut self.buf),
            ..Page::new(self.item_cap, self.field_cap)
        };
        clear(&mut self.buf);
    }

    /// The item or field [`Page::feed`] reported; [`Page::clear`] it once read.
    pub(crate) fn piece(&self) -> &[u8] {
        &self.buf
    }

    pub(crate) fn clear(&mut self) {
        clear(&mut self.buf);
    }

    /// The bytes held now: never more than the larger cap.
    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        self.buf.len()
    }

    /// Whether the page's closing brace was read.
    pub(crate) fn closed(&self) -> bool {
        self.at == At::Closed
    }

    /// Reads `data` up to the end of the first item or field that ends in it: the bytes taken,
    /// and what they ended.
    pub(crate) fn feed(&mut self, data: &[u8]) -> Result<(usize, PageEnd), Malformed> {
        let mut i = 0;
        while i < data.len() {
            let byte = data[i];
            let (taken, end) = self.byte(byte)?;
            if taken {
                i += 1;
            }
            if end != PageEnd::Open {
                return Ok((i, end));
            }
        }
        Ok((data.len(), PageEnd::Open))
    }

    /// One byte: whether it was taken (a value that ends before it leaves it to what follows),
    /// and what ended.
    fn byte(&mut self, byte: u8) -> Result<(bool, PageEnd), Malformed> {
        let blank = byte.is_ascii_whitespace();
        match self.at {
            At::Start
            | At::FirstKey
            | At::Key
            | At::Colon
            | At::AfterValue
            | At::FirstItem
            | At::Item
            | At::AfterItem
            | At::Closed
                if blank => {}
            At::Start if byte == b'{' => self.at = At::FirstKey,
            At::FirstKey if byte == b'}' => return self.close(),
            At::FirstKey | At::Key if byte == b'"' => {
                self.key_len = 0;
                self.key_long = false;
                self.at = At::InKey { escaped: false };
            }
            At::InKey { escaped: true } => self.at = At::InKey { escaped: false },
            At::InKey { escaped: false } => match byte {
                b'"' => self.at = At::Colon,
                b'\\' => {
                    // A key with an escape is none of the four.
                    self.key_long = true;
                    self.at = At::InKey { escaped: true };
                }
                _ if self.key_len < KEY_BYTES => {
                    self.key[self.key_len] = byte;
                    self.key_len += 1;
                }
                _ => self.key_long = true,
            },
            At::Colon if byte == b':' => self.at = At::Value(self.slot()?),
            At::Value(slot) if blank => self.at = At::Value(slot),
            At::Value(Slot::Items) => match byte {
                b'[' => self.at = At::FirstItem,
                b'n' => return self.begin(Slot::NoItems, byte),
                _ => return Err(Malformed),
            },
            At::Value(slot) => return self.begin(slot, byte),
            At::FirstItem if byte == b']' => self.at = At::AfterValue,
            At::FirstItem | At::Item => {
                if byte != b'{' {
                    // An item is an object.
                    return Err(Malformed);
                }
                return self.begin(Slot::Item, byte);
            }
            At::AfterItem if byte == b',' => self.at = At::Item,
            At::AfterItem if byte == b']' => self.at = At::AfterValue,
            At::AfterValue if byte == b',' => self.at = At::Key,
            At::AfterValue if byte == b'}' => return self.close(),
            At::InValue(slot, mut scan) => {
                let step = scan.step(byte);
                if step != Step::EndedBefore {
                    self.keep(slot, byte)?;
                }
                if step == Step::Inside {
                    self.at = At::InValue(slot, scan);
                    return Ok((true, PageEnd::Open));
                }
                self.at = if slot == Slot::Item {
                    At::AfterItem
                } else {
                    At::AfterValue
                };
                let end = self.ended(slot)?;
                if step == Step::EndedBefore {
                    // The byte belongs to what follows: read it there.
                    return match end {
                        PageEnd::Open => self.byte(byte),
                        end => Ok((false, end)),
                    };
                }
                return Ok((true, end));
            }
            _ => return Err(Malformed),
        }
        Ok((true, PageEnd::Open))
    }

    fn close(&mut self) -> Result<(bool, PageEnd), Malformed> {
        self.at = At::Closed;
        Ok((true, PageEnd::Closed))
    }

    /// The slot of the key just read; a second `items` is malformed.
    fn slot(&mut self) -> Result<Slot, Malformed> {
        let key = &self.key[..self.key_len];
        Ok(match key {
            _ if self.key_long => Slot::Skip,
            b"items" if self.items_seen => return Err(Malformed),
            b"items" => {
                self.items_seen = true;
                Slot::Items
            }
            b"kind" => Slot::Field(Field::Kind),
            b"apiVersion" => Slot::Field(Field::ApiVersion),
            b"metadata" => Slot::Field(Field::Metadata),
            _ => Slot::Skip,
        })
    }

    /// The first byte of a value.
    fn begin(&mut self, slot: Slot, byte: u8) -> Result<(bool, PageEnd), Malformed> {
        clear(&mut self.buf);
        self.dropping = false;
        let (scan, _) = Scan::begin(byte);
        self.keep(slot, byte)?;
        self.at = At::InValue(slot, scan);
        Ok((true, PageEnd::Open))
    }

    /// Keeps one byte of a value its slot keeps.
    fn keep(&mut self, slot: Slot, byte: u8) -> Result<(), Malformed> {
        let cap = match slot {
            Slot::Item if self.dropping => return Ok(()),
            Slot::Item => self.item_cap,
            Slot::Field(_) | Slot::NoItems => self.field_cap,
            Slot::Skip | Slot::Items => return Ok(()),
        };
        if self.buf.len() == cap {
            if slot != Slot::Item {
                return Err(Malformed);
            }
            clear(&mut self.buf);
            self.dropping = true;
            return Ok(());
        }
        push(&mut self.buf, &[byte], cap);
        Ok(())
    }

    /// What the end of a value in `slot` hands out.
    fn ended(&mut self, slot: Slot) -> Result<PageEnd, Malformed> {
        Ok(match slot {
            Slot::Item if self.dropping => {
                self.dropping = false;
                PageEnd::ItemTooLarge
            }
            Slot::Item => PageEnd::Item,
            Slot::Field(field) => PageEnd::Field(field),
            Slot::NoItems if self.buf == b"null" => {
                clear(&mut self.buf);
                PageEnd::Open
            }
            Slot::NoItems => return Err(Malformed),
            Slot::Skip | Slot::Items => PageEnd::Open,
        })
    }
}
