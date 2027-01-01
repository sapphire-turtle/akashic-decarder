//! Load-time static check: a script may not keep state outside one hook call.

const SIGNATURE: &[u8] = b"\x1bLua\x54\x00\x19\x93\r\n\x1a\n";
const OP_SETUPVAL: u32 = 10;
const OP_SETTABUP: u32 = 15;

/// Rejects a compiled chunk (`Function::dump(false)`) that assigns to a global or to a local
/// of the main chunk from inside a function.
///
/// Assignments run by the main chunk itself are load-time setup and are allowed: the chunk runs
/// once per library, before anything is frozen.
pub(crate) fn check_no_outer_state(bytecode: &[u8]) -> Result<(), String> {
    let mut r = Reader {
        bytes: bytecode,
        pos: 0,
    };
    r.header().ok_or("unsupported bytecode")?;
    let main = r.function().ok_or("unsupported bytecode")?;
    if r.pos != bytecode.len() {
        return Err("unsupported bytecode".to_string());
    }
    // The main chunk's only upvalue is `_ENV`, so every upvalue of main is outer.
    let outer: Vec<bool> = vec![true; main.upvalues.len()];
    check(&main, &outer, true)
}

struct Proto {
    code: Vec<u32>,
    constants: Vec<Option<String>>,
    /// (instack, idx) per upvalue.
    upvalues: Vec<(u8, u8)>,
    upvalue_names: Vec<Option<String>>,
    protos: Vec<Proto>,
}

impl Proto {
    fn upvalue_name(&self, i: usize) -> String {
        self.upvalue_names
            .get(i)
            .cloned()
            .flatten()
            .unwrap_or_else(|| "?".to_string())
    }
}

/// `outer[i]` says whether upvalue `i` of `f` reaches outside any hook call: `_ENV` or a local
/// of the main chunk.
fn check(f: &Proto, outer: &[bool], is_main: bool) -> Result<(), String> {
    for &i in &f.code {
        let op = i & 0x7F;
        let a = ((i >> 7) & 0xFF) as usize;
        let b = ((i >> 16) & 0xFF) as usize;
        match op {
            // Main has only `_ENV` as an upvalue; elsewhere `_ENV` is found by name.
            OP_SETTABUP if is_main || f.upvalue_name(a) == "_ENV" => {
                let key = f
                    .constants
                    .get(b)
                    .cloned()
                    .flatten()
                    .unwrap_or_else(|| "?".to_string());
                return Err(format!("assigns to global '{key}'"));
            }
            OP_SETUPVAL if outer.get(b).copied().unwrap_or(true) => {
                return Err(format!("assigns to outer local '{}'", f.upvalue_name(b)));
            }
            _ => {}
        }
    }
    for child in &f.protos {
        let child_outer: Vec<bool> = child
            .upvalues
            .iter()
            .map(|&(instack, idx)| {
                if instack == 1 {
                    is_main
                } else {
                    outer.get(idx as usize).copied().unwrap_or(true)
                }
            })
            .collect();
        check(child, &child_outer, false)?;
    }
    Ok(())
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.pos.checked_add(n)?;
        let s = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|s| s[0])
    }

    fn varint(&mut self) -> Option<usize> {
        let mut x: usize = 0;
        loop {
            let b = self.byte()?;
            x = x.checked_mul(128)? | (b & 0x7F) as usize;
            if b & 0x80 != 0 {
                return Some(x);
            }
        }
    }

    fn string(&mut self) -> Option<Option<String>> {
        let size = self.varint()?;
        if size == 0 {
            return Some(None);
        }
        let s = self.take(size - 1)?;
        Some(Some(String::from_utf8_lossy(s).into_owned()))
    }

    fn header(&mut self) -> Option<()> {
        if self.take(SIGNATURE.len())? != SIGNATURE {
            return None;
        }
        if self.take(3)? != [4, 8, 8] {
            return None;
        }
        if i64::from_le_bytes(self.take(8)?.try_into().ok()?) != 0x5678 {
            return None;
        }
        if f64::from_le_bytes(self.take(8)?.try_into().ok()?) != 370.5 {
            return None;
        }
        self.byte()?; // the main chunk's upvalue count, repeated in its own upvalue list
        Some(())
    }

    fn function(&mut self) -> Option<Proto> {
        self.string()?; // source
        self.varint()?; // linedefined
        self.varint()?; // lastlinedefined
        self.take(3)?; // numparams, is_vararg, maxstacksize
        let n = self.varint()?;
        let code = self
            .take(n.checked_mul(4)?)?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        let n = self.varint()?;
        let mut constants = Vec::with_capacity(n.min(1 << 16));
        for _ in 0..n {
            constants.push(match self.byte()? {
                0 | 1 | 17 => None,
                3 | 19 => {
                    self.take(8)?;
                    None
                }
                4 | 20 => self.string()?,
                _ => return None,
            });
        }
        let n = self.varint()?;
        let mut upvalues = Vec::with_capacity(n.min(256));
        for _ in 0..n {
            let s = self.take(3)?;
            upvalues.push((s[0], s[1]));
        }
        let n = self.varint()?;
        let mut protos = Vec::with_capacity(n.min(1 << 16));
        for _ in 0..n {
            protos.push(self.function()?);
        }
        let n = self.varint()?;
        self.take(n)?; // lineinfo
        for _ in 0..self.varint()? {
            self.varint()?;
            self.varint()?;
        }
        for _ in 0..self.varint()? {
            self.string()?;
            self.varint()?;
            self.varint()?;
        }
        let n = self.varint()?;
        let mut upvalue_names = Vec::with_capacity(n.min(256));
        for _ in 0..n {
            upvalue_names.push(self.string()?);
        }
        Some(Proto {
            code,
            constants,
            upvalues,
            upvalue_names,
            protos,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::check_no_outer_state;

    fn check(src: &str) -> Result<(), String> {
        let lua = mlua::Lua::new();
        let f = lua.load(src).into_function().expect("compiles");
        check_no_outer_state(&f.dump(false))
    }

    #[test]
    fn rejects_global_assignment() {
        assert!(check("x = 1 return {}").unwrap_err().contains("global 'x'"));
    }

    #[test]
    fn rejects_global_assignment_in_function() {
        assert!(
            check("return { f = function() y = 2 end }")
                .unwrap_err()
                .contains("global 'y'")
        );
    }

    #[test]
    fn rejects_assignment_to_chunk_local() {
        let err = check("local n = 0 return { f = function() n = n + 1 end }").unwrap_err();
        assert!(err.contains("outer local 'n'"), "{err}");
    }

    #[test]
    fn rejects_through_nested_closures() {
        assert!(
            check("local n = 0 return { f = function() return function() n = 1 end end }").is_err()
        );
    }

    #[test]
    fn rejects_env_reassignment() {
        assert!(check("return { f = function() _ENV = {} end }").is_err());
    }

    #[test]
    fn accepts_hook_local_in_inner_closure() {
        check("return { f = function() local c = 0 local g = function() c = c + 1 end g() return c end }").unwrap();
    }

    #[test]
    fn accepts_load_time_chunk_locals() {
        check("local t = {} t.x = 1 local n = 0 n = 2 return t").unwrap();
    }

    #[test]
    fn rejects_garbage() {
        assert!(check_no_outer_state(b"not bytecode").is_err());
    }
}
