//! Deadline-checked stdlib doors: see [`install_deadline_guards`].
//! Split out of `lib.rs` when the coercion doors pushed it past
//! the per-file size budget.

use std::sync::{Arc, Mutex};

use crate::{InvocationState, LuaError, check_invocation_deadline, coercible_string_bytes};

/// Maximum conversion directives (`%` bytes) one `os.date` call
/// may expand. Each directive runs a `strftime`-class expansion
/// in C with no Lua instructions for the hook to count, so the
/// deadline door alone cannot bound a single call: measured,
/// 500k `%Y` directives took about 145 ms and 1.25M ran about
/// 320 ms before the memory cap stopped the call — past the
/// 250 ms hook budget in one uninterruptible call. This cap
/// bounds one call to roughly 20 ms of that measured cost while
/// staying orders of magnitude above any real date format (a
/// full timestamp uses under a dozen directives). Literal text
/// is not counted: copying it is memory-cap-bounded and cheap
/// (2 MB of literals measured about 7 ms).
pub(crate) const MAX_OS_DATE_DIRECTIVES: usize = 65_536;

/// Refuse an `os.date` format whose directive count exceeds
/// [`MAX_OS_DATE_DIRECTIVES`], as an ordinary Lua error the
/// plugin can `pcall`-catch and fall back from.
fn check_os_date_budget(format: &[u8]) -> mlua::Result<()> {
    let mut directives = 0usize;
    for &byte in format {
        if byte == b'%' {
            directives += 1;
            if directives > MAX_OS_DATE_DIRECTIVES {
                return Err(mlua::Error::RuntimeError(format!(
                    "os.date refused: format exceeds the sandbox budget ({MAX_OS_DATE_DIRECTIVES} directives); use a shorter date format"
                )));
            }
        }
    }
    Ok(())
}

/// Wrap every remaining stdlib C call whose cost scales with a
/// plugin-controlled input size — the constructors
/// (`string.format`, `string.rep`), the string
/// transforms and codecs (`upper`/`lower`/`reverse`/`sub`/
/// `byte`/`pack`/`packsize`/`unpack`/`dump`), the `utf8` scans
/// (`len`/`codepoint`/`offset`), and `os.date` (expands its
/// format directive by directive) — with the deadline check
/// alone, in the real library tables before the read-only
/// proxies seal them. Each is linear in an input or output the
/// memory cap bounds (`format` width/precision are capped by
/// Lua itself), so no work estimate is needed; but a loop of
/// them executes few instructions per call, so the counting
/// hook can notice a breached deadline far too late (measured
/// past a zero budget: about 2.1 s for an `os.date` loop over a
/// 100 KB format, about 550 ms for `utf8.len` over 1 MB, about
/// 300 ms for a `rep` loop). Checking at the door bounds the
/// overshoot to the single call in flight, the same deadline
/// half the pattern and sort guards carry. Scalar-cost doors
/// (`os.time`/`clock`/`difftime`, `string.len`) and
/// argument-count-bounded doors (`table.pack`) need no check:
/// the hook counts the Lua loop around them at the same rate
/// they burn time. Arguments and
/// results pass through untouched, including method syntax
/// (`("x"):rep(3)` resolves through the same string table) and
/// multi-return doors (`string.byte`, `table.unpack`).
/// `os.date` is the one door that also carries a work budget
/// (see [`MAX_OS_DATE_DIRECTIVES`]): its per-directive cost is
/// high enough that a single call can outrun the hook budget
/// before the memory cap stops it, where the other doors
/// measured well under budget at the cap.
/// The `math.*` functions, `string.char`/`utf8.char`, and the
/// `tonumber`/`select` globals ride the same guard: their numeric
/// arguments coerce from strings, and the C parser scans the whole
/// plugin-sized digit string uncounted (measured past a zero
/// budget: 200 `tonumber` calls over a 1 MB digit string ran about
/// 650 ms, `math.floor`/`tointeger` about 570-730 ms, leading-zero
/// `char`/`select` forms about 225-280 ms). Arithmetic operators
/// coerce inside the VM with no door to wrap; that overshoot stays
/// bounded by the counting-hook interval.
pub(crate) fn install_deadline_guards(
    lua: &mlua::Lua,
    state: &Arc<Mutex<InvocationState>>,
) -> Result<(), LuaError> {
    // An empty library names the globals table itself.
    let mut doors = vec![
        ("", "tonumber"),
        ("", "select"),
        ("string", "format"),
        ("string", "rep"),
        ("string", "upper"),
        ("string", "lower"),
        ("string", "reverse"),
        ("string", "sub"),
        ("string", "byte"),
        ("string", "pack"),
        ("string", "packsize"),
        ("string", "unpack"),
        ("string", "dump"),
        ("string", "char"),
        ("utf8", "len"),
        ("utf8", "codepoint"),
        ("utf8", "offset"),
        ("utf8", "char"),
        ("os", "date"),
    ];
    // Every `math` function coerces string arguments through the
    // same C parser, so the whole library rides the guard.
    doors.extend(
        [
            "abs",
            "acos",
            "asin",
            "atan",
            "ceil",
            "cos",
            "deg",
            "exp",
            "floor",
            "fmod",
            "log",
            "max",
            "min",
            "modf",
            "rad",
            "random",
            "randomseed",
            "sin",
            "sqrt",
            "tan",
            "tointeger",
            "type",
            "ult",
        ]
        .map(|name| ("math", name)),
    );
    for (library, name) in doors {
        let library_tbl: mlua::Table = if library.is_empty() {
            lua.globals()
        } else {
            lua.globals()
                .get(library)
                .map_err(|e| LuaError::Init(e.to_string()))?
        };
        let original: mlua::Function = library_tbl
            .get(name)
            .map_err(|e| LuaError::Init(e.to_string()))?;
        let state = Arc::clone(state);
        let is_os_date = library == "os" && name == "date";
        let wrapper = lua
            .create_function(
                move |lua,
                      args: mlua::Variadic<mlua::Value>|
                      -> mlua::Result<mlua::Variadic<mlua::Value>> {
                    check_invocation_deadline(&state)?;
                    if is_os_date {
                        // A missing/nil format defaults inside the
                        // real function; a non-string delegates so
                        // it raises its own type error. Numbers
                        // coerce the way Lua coerces them.
                        match args.first() {
                            Some(mlua::Value::String(format)) => {
                                check_os_date_budget(&format.as_bytes())?;
                            }
                            Some(value) => {
                                if let Some(format) = coercible_string_bytes(lua, value) {
                                    check_os_date_budget(&format)?;
                                }
                            }
                            None => {}
                        }
                    }
                    original.call(args)
                },
            )
            .map_err(|e| LuaError::Init(e.to_string()))?;
        library_tbl
            .set(name, wrapper)
            .map_err(|e| LuaError::Init(e.to_string()))?;
    }
    Ok(())
}
