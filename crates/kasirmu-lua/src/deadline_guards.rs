//! Deadline-checked stdlib doors: see [`install_deadline_guards`].
//! Split out of `lib.rs` when the coercion doors pushed it past
//! the per-file size budget.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::{InvocationState, LuaError, coercible_string_bytes};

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

/// Maximum `__tostring` conversions one `string.format` call may
/// perform. `format` invokes the metamethod once per `%s`
/// conversion inside its one C call, executing no Lua
/// instructions between conversions, so neither the counting
/// hook nor the deadline door check at entry can interrupt it:
/// measured, repeating one table whose `__tostring` is a host
/// binding through `table.unpack` into 2 048 `%s` conversions
/// fired that binding 2 048 times over about 2.5 s against a
/// 50 ms hook budget (a Lua `__tostring` swapping itself to the
/// host binding on the first conversion is the same shape, the
/// mid-sort `__lt` swap one door over). Unlike the `gsub`
/// replacement, the metamethod cannot be wrapped with a
/// per-call deadline check -- it is looked up fresh per
/// conversion, so a swap would shed the wrapper -- so the door
/// budgets the conversion count instead, refusing before the
/// first conversion runs. The count is over object conversions,
/// not only arguments already carrying `__tostring` when the
/// scan runs: a Lua `__tostring` on an early conversion can
/// install a host `__tostring` into a metatable shared by later,
/// initially bare object arguments (the mid-sort `__lt` swap one
/// step removed), arming every later conversion the scan charged
/// nothing for. Bare objects in a call with no `__tostring`
/// conversion at all stay uncharged, because no code runs during
/// such a call to arm them. Eight objects in one format string
/// is far beyond receipt-line formatting; more belong in a Lua
/// loop, where each `tostring` is instruction-counted.
const MAX_FORMAT_TOSTRING_CONVERSIONS: usize = 8;

/// Maximum total bytes of numeric-string arguments one call may
/// coerce at a variadic door. Every numeric conversion or
/// argument runs Lua's C number parser over the whole string,
/// so repeating one 1 MB digit string through `table.unpack`
/// into 1 024 arguments parses about 1 GB inside one C call
/// (measured about 1.45 s for `string.format` `%d` conversions,
/// about 1.13-1.19 s for `string.char`/`utf8.char`/
/// `string.pack`, against a 50 ms hook budget) while the
/// few-KB output never trips the memory cap. This is the
/// `tonumber`/`math.*` coercion charge summed over the
/// arguments one call coerces; short numeric strings stay
/// legitimate in any count.
const MAX_COERCED_BYTES_PER_CALL: usize = 65_536;

/// The refusal every coerced-bytes budget raises, naming the
/// door so a plugin author can find the call to fix.
fn coerced_bytes_refusal(door: &str) -> mlua::Error {
    mlua::Error::RuntimeError(format!(
        "{door} refused: numeric-string arguments exceed the sandbox budget ({MAX_COERCED_BYTES_PER_CALL} coerced bytes in one call); pass numbers instead of digit strings"
    ))
}

/// Charge the string arguments in `args` against
/// [`MAX_COERCED_BYTES_PER_CALL`] for a door that coerces every
/// argument numerically (`string.char`, `utf8.char`,
/// `math.max`, `math.min`).
fn check_coerced_bytes(door: &str, args: &[mlua::Value]) -> mlua::Result<()> {
    let mut coerced_bytes = 0usize;
    for arg in args {
        if let mlua::Value::String(text) = arg {
            coerced_bytes = coerced_bytes.saturating_add(text.as_bytes().len());
            if coerced_bytes > MAX_COERCED_BYTES_PER_CALL {
                return Err(coerced_bytes_refusal(door));
            }
        }
    }
    Ok(())
}

/// Refuse a `string.pack` call whose numeric options would
/// coerce over [`MAX_COERCED_BYTES_PER_CALL`] of digit strings.
/// The scan mirrors Lua's pack grammar (`getoption` in
/// `lstrlib.c`): integer/float options (`bBhHlLjJTfnd`, `i`/`I`
/// with an optional size) consume and coerce one argument;
/// string options (`c` with a size, `s` with an optional
/// length size, `z`) consume one argument whose bytes are
/// copied to the output, not parsed, so they are not charged;
/// `x` pads, `X` takes its alignment from the following option
/// without consuming an argument, and `<`, `>`, `=`, `!` with
/// an optional size, and spaces configure without consuming.
/// Scanning stops at the first option Lua itself would refuse
/// as invalid, or when arguments run out: the real function
/// then errors after coercing only the arguments already
/// charged here.
fn check_pack_budget(format: &[u8], args: &[mlua::Value]) -> mlua::Result<()> {
    let mut coerced_bytes = 0usize;
    let mut arg_index = 0usize;
    let mut i = 0usize;
    // Skip one option's trailing size digits, if any.
    let skip_digits = |format: &[u8], i: &mut usize| {
        while format.get(*i).is_some_and(u8::is_ascii_digit) {
            *i += 1;
        }
    };
    while i < format.len() {
        let option = format[i];
        i += 1;
        match option {
            b' ' | b'<' | b'>' | b'=' | b'x' => {}
            b'!' => skip_digits(format, &mut i),
            b'X' => {
                // The following option names the alignment only;
                // it consumes no argument.
                if i >= format.len() {
                    break;
                }
                i += 1;
                skip_digits(format, &mut i);
            }
            b'b' | b'B' | b'h' | b'H' | b'l' | b'L' | b'j' | b'J' | b'T' | b'f' | b'n' | b'd'
            | b'i' | b'I' | b'c' | b's' | b'z' => {
                if matches!(option, b'i' | b'I' | b'c' | b's') {
                    skip_digits(format, &mut i);
                }
                let Some(arg) = args.get(arg_index) else {
                    break;
                };
                arg_index += 1;
                if !matches!(option, b'c' | b's' | b'z')
                    && let mlua::Value::String(text) = arg
                {
                    coerced_bytes = coerced_bytes.saturating_add(text.as_bytes().len());
                    if coerced_bytes > MAX_COERCED_BYTES_PER_CALL {
                        return Err(coerced_bytes_refusal("string.pack"));
                    }
                }
            }
            _ => break,
        }
    }
    Ok(())
}

/// Whether a value carries a `__tostring` metamethod `format`'s
/// `%s` conversion would invoke. Only tables and userdata can
/// carry one a plugin controls; the lookup is raw, exactly as
/// metamethod dispatch is.
fn has_tostring_metamethod(value: &mlua::Value) -> bool {
    match value {
        mlua::Value::Table(table) => table.metatable().is_some_and(|mt| {
            mt.raw_get::<mlua::Value>("__tostring")
                .is_ok_and(|v| !matches!(v, mlua::Value::Nil))
        }),
        mlua::Value::UserData(userdata) => userdata
            .metatable()
            .is_ok_and(|mt| mt.contains("__tostring").unwrap_or(false)),
        _ => false,
    }
}

/// Refuse a `string.format` call whose conversions would run
/// over the sandbox budgets above, as an ordinary Lua error the
/// plugin can `pcall`-catch. The scan mirrors Lua's own format
/// grammar (`getformat` in `lstrlib.c`): `%%` is a literal, and
/// any other conversion is a span of flag/width/precision bytes
/// (`-+ #0`, digits, `.`) followed by one specifier character,
/// consuming the next argument in order. Scanning stops at the
/// first specifier Lua itself would refuse as invalid, or when
/// arguments run out: in both cases the real function errors
/// after performing only the conversions already charged here,
/// so delegating stays inside the budgets.
fn check_format_budget(format: &[u8], args: &[mlua::Value]) -> mlua::Result<()> {
    let mut tostring_conversions = 0usize;
    let mut object_conversions = 0usize;
    let mut coerced_bytes = 0usize;
    let mut arg_index = 0usize;
    let mut i = 0usize;
    while i < format.len() {
        if format[i] != b'%' {
            i += 1;
            continue;
        }
        i += 1;
        if format.get(i) == Some(&b'%') {
            i += 1;
            continue;
        }
        while format
            .get(i)
            .is_some_and(|b| matches!(b, b'-' | b'+' | b' ' | b'#' | b'0'..=b'9' | b'.'))
        {
            i += 1;
        }
        let Some(&specifier) = format.get(i) else {
            break;
        };
        i += 1;
        if !matches!(
            specifier,
            b'a' | b'A'
                | b'c'
                | b'd'
                | b'e'
                | b'E'
                | b'f'
                | b'g'
                | b'G'
                | b'i'
                | b'o'
                | b'p'
                | b'q'
                | b's'
                | b'u'
                | b'x'
                | b'X'
        ) {
            break;
        }
        let Some(arg) = args.get(arg_index) else {
            break;
        };
        arg_index += 1;
        match specifier {
            b's' => {
                if matches!(arg, mlua::Value::Table(_) | mlua::Value::UserData(_)) {
                    object_conversions += 1;
                }
                if has_tostring_metamethod(arg) {
                    tostring_conversions += 1;
                    if tostring_conversions > MAX_FORMAT_TOSTRING_CONVERSIONS {
                        return Err(mlua::Error::RuntimeError(format!(
                            "string.format refused: more than {MAX_FORMAT_TOSTRING_CONVERSIONS} __tostring conversions in one call exceeds the sandbox budget; format fewer objects per call"
                        )));
                    }
                }
            }
            b'a' | b'A' | b'c' | b'd' | b'e' | b'E' | b'f' | b'g' | b'G' | b'i' | b'o' | b'u'
            | b'x' | b'X' => {
                if let mlua::Value::String(text) = arg {
                    coerced_bytes = coerced_bytes.saturating_add(text.as_bytes().len());
                    if coerced_bytes > MAX_COERCED_BYTES_PER_CALL {
                        return Err(coerced_bytes_refusal("string.format"));
                    }
                }
            }
            _ => {}
        }
    }
    // Arming check (see MAX_FORMAT_TOSTRING_CONVERSIONS): once
    // any conversion in the call can run code, every object
    // conversion counts, because that code can install a host
    // `__tostring` on objects the scan saw as bare. Conversions
    // past an invalid specifier or missing argument never run,
    // so only the scanned prefix is charged here.
    if tostring_conversions > 0 && object_conversions > MAX_FORMAT_TOSTRING_CONVERSIONS {
        return Err(mlua::Error::RuntimeError(format!(
            "string.format refused: more than {MAX_FORMAT_TOSTRING_CONVERSIONS} object conversions in one call with a __tostring conversion exceeds the sandbox budget; format fewer objects per call"
        )));
    }
    Ok(())
}

/// Replace the counting hook with one that errors on *every*
/// instruction, so a budget abort unwinds through any nesting of
/// `pcall` instead of being caught and retried (see
/// `install_budget_hook` in `lib.rs`). If the poison hook cannot be
/// installed the counting hook remains and `poisoned` makes it
/// error again at the next interval, so the abort stays bounded.
pub(crate) fn install_poison_hook(lua: &mlua::Lua, message: &str) {
    let poison_message = message.to_string();
    if let Err(e) = lua.set_hook(
        mlua::HookTriggers::new().every_nth_instruction(1),
        move |_, _| Err(mlua::Error::RuntimeError(poison_message.clone())),
    ) {
        tracing::error!(error = %e, "failed to install Lua poison hook");
    }
}

/// The deadline half of the pattern guard: the counting hook only
/// fires every [`HOOK_INTERVAL`] instructions, so a loop of
/// individually admitted C calls could otherwise run far past the
/// invocation deadline before any check. Checking here bounds the
/// overshoot to the single call already in flight. A breach
/// poisons the invocation exactly as the hook's does -- flag
/// *and* every-instruction poison hook: setting the flag alone
/// left the counting hook at its interval, so a hook that
/// `pcall`-caught the door abort and returned within the interval
/// reported success past its deadline.
pub(crate) fn check_invocation_deadline(
    lua: &mlua::Lua,
    state: &Arc<Mutex<InvocationState>>,
) -> mlua::Result<()> {
    let breach = {
        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
        if state.poisoned {
            Some("script aborted: invocation budget exceeded")
        } else if state.deadline.is_some_and(|d| Instant::now() >= d) {
            state.poisoned = true;
            Some("script aborted: invocation deadline exceeded")
        } else {
            None
        }
    };
    match breach {
        None => Ok(()),
        Some(message) => {
            install_poison_hook(lua, message);
            Err(mlua::Error::RuntimeError(message.to_string()))
        }
    }
}

/// Wrap every remaining stdlib C call whose cost scales with a
/// plugin-controlled input size — the constructors
/// (`string.format`, `string.rep`), the string
/// transforms and codecs (`upper`/`lower`/`reverse`/`sub`/
/// `byte`/`pack`/`packsize`/`unpack`), the `utf8` scans
/// (`len`/`codepoint`/`offset`), `os.date` (expands its
/// format directive by directive), and `os.time` (its table
/// fields coerce through the C number parser) — with the
/// deadline check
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
/// (`os.clock`/`difftime`, `string.len`) and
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
/// measured well under budget at the cap. `string.format`
/// carries the conversion budgets above for the same reason:
/// its per-conversion `__tostring` calls and numeric-string
/// coercions repeat inside the one C call, bounded by neither
/// the output size nor the memory cap, and the variadic
/// numeric doors (`string.char`, `utf8.char`, `math.max`/`min`,
/// `string.pack`'s numeric options) share the summed
/// coerced-bytes budget.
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
        ("string", "char"),
        ("utf8", "len"),
        ("utf8", "codepoint"),
        ("utf8", "offset"),
        ("utf8", "char"),
        ("os", "date"),
        // `os.time` looks scalar, but its table form coerces
        // six plugin-controlled fields (`year`/`month`/`day`/
        // `hour`/`min`/`sec`) through the C number
        // parser, so one call can parse six plugin-sized
        // digit strings uncounted -- the `tonumber` shape.
        ("os", "time"),
    ];
    // Every `math` function coerces string arguments through the
    // same C parser, so the whole library rides the guard --
    // including the compat functions this Lua build exposes
    // (`atan2`, `cosh`, `frexp`, `ldexp`, `log10`, `pow`,
    // `sinh`, `tanh`), which a census of the sandbox `math`
    // table found reachable but missing from this list.
    doors.extend(
        [
            "abs",
            "acos",
            "asin",
            "atan",
            "atan2",
            "ceil",
            "cos",
            "cosh",
            "deg",
            "exp",
            "floor",
            "fmod",
            "frexp",
            "ldexp",
            "log",
            "log10",
            "max",
            "min",
            "modf",
            "pow",
            "rad",
            "random",
            "sin",
            "sinh",
            "sqrt",
            "tan",
            "tanh",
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
        let is_string_format = library == "string" && name == "format";
        let is_string_pack = library == "string" && name == "pack";
        // Doors that coerce every argument numerically: the
        // charge is over the whole argument list, under the
        // door's own name.
        let variadic_numeric_door = match (library, name) {
            ("string", "char") => Some("string.char"),
            ("utf8", "char") => Some("utf8.char"),
            ("math", "max") => Some("math.max"),
            ("math", "min") => Some("math.min"),
            _ => None,
        };
        let wrapper = lua
            .create_function(
                move |lua,
                      args: mlua::Variadic<mlua::Value>|
                      -> mlua::Result<mlua::Variadic<mlua::Value>> {
                    check_invocation_deadline(lua, &state)?;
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
                    if let Some(door) = variadic_numeric_door {
                        check_coerced_bytes(door, &args)?;
                    }
                    if is_string_pack {
                        if let Some(format) =
                            args.first().and_then(|v| coercible_string_bytes(lua, v))
                        {
                            check_pack_budget(&format, &args[1..])?;
                        }
                    }
                    if is_string_format {
                        // The format string coerces the way Lua
                        // coerces it (a number formats as its
                        // decimal text, naming no conversions); a
                        // non-string delegates so the real function
                        // raises its own type error.
                        if let Some(format) =
                            args.first().and_then(|v| coercible_string_bytes(lua, v))
                        {
                            check_format_budget(&format, &args[1..])?;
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
