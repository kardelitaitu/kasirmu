use super::*;

fn make_lua() -> Lua {
    Lua::new()
}

#[test]
fn new_bridge_is_empty() {
    let bridge = LuaEventBridge::new();
    assert_eq!(bridge.event_count(), 0);
    assert_eq!(bridge.callback_count(), 0);
    assert!(!bridge.has_callbacks("sale.completed"));
}

#[test]
fn default_bridge_is_empty() {
    let bridge = LuaEventBridge::default();
    assert_eq!(bridge.event_count(), 0);
}

#[test]
fn register_single_callback() {
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let func = lua.create_function(|_, ()| Ok(())).unwrap();
    bridge.register(&lua, "test.event".into(), func).unwrap();

    assert_eq!(bridge.event_count(), 1);
    assert_eq!(bridge.callback_count(), 1);
    assert!(bridge.has_callbacks("test.event"));
    assert!(!bridge.has_callbacks("other.event"));
}

#[test]
fn register_multiple_callbacks_same_event() {
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let f1 = lua.create_function(|_, ()| Ok(())).unwrap();
    let f2 = lua.create_function(|_, ()| Ok(())).unwrap();

    bridge.register(&lua, "evt".into(), f1).unwrap();
    bridge.register(&lua, "evt".into(), f2).unwrap();

    assert_eq!(bridge.event_count(), 1);
    assert_eq!(bridge.callback_count(), 2);
}

#[test]
fn fire_unregistered_event_is_ok() {
    let lua = make_lua();
    let bridge = LuaEventBridge::new();

    let result = bridge.fire(&lua, "nonexistent", Value::Nil);
    assert!(result.is_ok());
}

#[test]
fn fire_invokes_callback() {
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let globals = lua.globals();
    globals.set("called", false).unwrap();

    let func = lua
        .create_function(|lua, ()| {
            lua.globals().set("called", true)?;
            Ok(())
        })
        .unwrap();

    bridge.register(&lua, "test.event".into(), func).unwrap();
    bridge.fire(&lua, "test.event", Value::Nil).unwrap();

    let called: bool = globals.get("called").unwrap();
    assert!(called, "callback should have set 'called' to true");
}

#[test]
fn fire_passes_arguments() {
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let globals = lua.globals();
    globals.set("received_val", 0i64).unwrap();

    let func = lua
        .create_function(move |lua, args: Value| {
            if let Value::Table(tbl) = args {
                let val: i64 = tbl.get("amount")?;
                lua.globals().set("received_val", val)?;
            }
            Ok(())
        })
        .unwrap();

    bridge.register(&lua, "test.event".into(), func).unwrap();

    let args = lua.create_table().unwrap();
    args.set("amount", 42i64).unwrap();

    bridge.fire(&lua, "test.event", Value::Table(args)).unwrap();

    let received: i64 = globals.get("received_val").unwrap();
    assert_eq!(received, 42);
}

#[test]
fn fire_handles_callback_error() {
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let func = lua
        .create_function(|_, ()| Err::<(), _>(mlua::Error::RuntimeError("deliberate fail".into())))
        .unwrap();

    bridge.register(&lua, "test.event".into(), func).unwrap();

    let result = bridge.fire(&lua, "test.event", Value::Nil);
    assert!(result.is_err());
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("deliberate fail"),
        "error should contain inner Lua error message, got: {err_msg}"
    );
}

#[test]
fn fire_partial_success_clears_error() {
    // Failure BEFORE success must still return Ok (documented contract).
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let f_bad = lua
        .create_function(|_, ()| Err::<(), _>(mlua::Error::RuntimeError("fail 1".into())))
        .unwrap();
    let f_good = lua.create_function(|_, ()| Ok(())).unwrap();

    bridge.register(&lua, "bad.event".into(), f_bad).unwrap();
    bridge.register(&lua, "bad.event".into(), f_good).unwrap();

    let result = bridge.fire(&lua, "bad.event", Value::Nil);
    assert!(
        result.is_ok(),
        "if at least one callback succeeds, fire should return Ok"
    );
}

#[test]
fn fire_success_then_failure_is_still_ok() {
    // PLG-05 regression: success-then-failure previously returned Err
    // because the error was cleared on success and re-set on the later
    // failure — order-dependent and contrary to the documented contract.
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let f_good = lua.create_function(|_, ()| Ok(())).unwrap();
    let f_bad = lua
        .create_function(|_, ()| Err::<(), _>(mlua::Error::RuntimeError("fail 2".into())))
        .unwrap();

    bridge.register(&lua, "order.event".into(), f_good).unwrap();
    bridge.register(&lua, "order.event".into(), f_bad).unwrap();

    let result = bridge.fire(&lua, "order.event", Value::Nil);
    assert!(
        result.is_ok(),
        "success-then-failure must still be Ok (at least one succeeded)"
    );
}

#[test]
fn fire_all_fail_returns_aggregated_error() {
    // PLG-05: when EVERY callback fails, fire must return Err with the
    // individual errors joined, regardless of order.
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let f1 = lua
        .create_function(|_, ()| Err::<(), _>(mlua::Error::RuntimeError("fail A".into())))
        .unwrap();
    let f2 = lua
        .create_function(|_, ()| Err::<(), _>(mlua::Error::RuntimeError("fail B".into())))
        .unwrap();

    bridge.register(&lua, "allfail.event".into(), f1).unwrap();
    bridge.register(&lua, "allfail.event".into(), f2).unwrap();

    let result = bridge.fire(&lua, "allfail.event", Value::Nil);
    assert!(result.is_err(), "all-failed must return Err");
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("fail A") && err_msg.contains("fail B"),
        "aggregated error should contain every callback failure, got: {err_msg}"
    );
    assert!(
        err_msg.contains("all 2 callbacks"),
        "error should report the count, got: {err_msg}"
    );
}

#[test]
fn fire_all_fail_returns_err_in_reverse_order_too() {
    // Order independence: all-failed must be Err in any registration order.
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let f1 = lua
        .create_function(|_, ()| Err::<(), _>(mlua::Error::RuntimeError("fail X".into())))
        .unwrap();
    let f2 = lua
        .create_function(|_, ()| Err::<(), _>(mlua::Error::RuntimeError("fail Y".into())))
        .unwrap();

    bridge.register(&lua, "rev.event".into(), f2).unwrap();
    bridge.register(&lua, "rev.event".into(), f1).unwrap();

    let result = bridge.fire(&lua, "rev.event", Value::Nil);
    assert!(
        result.is_err(),
        "all-failed must be Err regardless of order"
    );
}

#[test]
fn fire_zero_callbacks_is_ok() {
    let lua = make_lua();
    let bridge = LuaEventBridge::new();
    let result = bridge.fire(&lua, "none.event", Value::Nil);
    assert!(result.is_ok());
}

#[test]
fn remove_owner_removes_only_that_plugins_callbacks() {
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let f_a = lua.create_function(|_, ()| Ok(())).unwrap();
    let f_b = lua.create_function(|_, ()| Ok(())).unwrap();

    bridge
        .register_for("plugin-a".into(), &lua, "evt".into(), f_a)
        .unwrap();
    bridge
        .register_for("plugin-b".into(), &lua, "evt".into(), f_b)
        .unwrap();

    assert_eq!(bridge.callback_count(), 2);
    bridge.remove_owner("plugin-a");

    assert_eq!(bridge.callback_count(), 1);
    assert!(bridge.has_callbacks("evt"));
}

#[test]
fn remove_owner_across_multiple_events() {
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let f1 = lua.create_function(|_, ()| Ok(())).unwrap();
    let f2 = lua.create_function(|_, ()| Ok(())).unwrap();
    let f3 = lua.create_function(|_, ()| Ok(())).unwrap();

    bridge
        .register_for("p1".into(), &lua, "e1".into(), f1)
        .unwrap();
    bridge
        .register_for("p1".into(), &lua, "e2".into(), f2)
        .unwrap();
    bridge
        .register_for("p2".into(), &lua, "e2".into(), f3)
        .unwrap();

    assert_eq!(bridge.event_count(), 2);
    bridge.remove_owner("p1");

    // e1 is now empty and should be dropped; e2 keeps only p2's callback.
    assert_eq!(bridge.event_count(), 1);
    assert!(!bridge.has_callbacks("e1"));
    assert!(bridge.has_callbacks("e2"));
    assert_eq!(bridge.callback_count(), 1);
}

#[test]
fn remove_owner_with_empty_owner_is_noop() {
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();
    let f = lua.create_function(|_, ()| Ok(())).unwrap();
    bridge.register(&lua, "evt".into(), f).unwrap();

    // System callbacks (empty owner) are never removed by owner cleanup.
    bridge.remove_owner("");
    assert_eq!(bridge.callback_count(), 1);
}

#[test]
fn register_for_and_fire_with_owner() {
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let globals = lua.globals();
    globals.set("owner_called", false).unwrap();
    let f = lua
        .create_function(|lua, ()| {
            lua.globals().set("owner_called", true)?;
            Ok(())
        })
        .unwrap();
    bridge
        .register_for("plug".into(), &lua, "evt".into(), f)
        .unwrap();

    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    let called: bool = globals.get("owner_called").unwrap();
    assert!(called);
}

#[test]
fn off_removes_callbacks_for_event() {
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let f1 = lua.create_function(|_, ()| Ok(())).unwrap();
    let f2 = lua.create_function(|_, ()| Ok(())).unwrap();

    bridge.register(&lua, "evt1".into(), f1).unwrap();
    bridge.register(&lua, "evt2".into(), f2).unwrap();

    assert_eq!(bridge.event_count(), 2);

    bridge.off("evt1");

    assert_eq!(bridge.event_count(), 1);
    assert!(!bridge.has_callbacks("evt1"));
    assert!(bridge.has_callbacks("evt2"));
}

#[test]
fn clear_removes_all_callbacks() {
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();

    let f1 = lua.create_function(|_, ()| Ok(())).unwrap();
    let f2 = lua.create_function(|_, ()| Ok(())).unwrap();

    bridge.register(&lua, "evt1".into(), f1).unwrap();
    bridge.register(&lua, "evt2".into(), f2).unwrap();

    bridge.clear();

    assert_eq!(bridge.event_count(), 0);
    assert_eq!(bridge.callback_count(), 0);
}

fn counting_callback(lua: &Lua) -> Function {
    lua.create_function(|lua, ()| {
        let n: i64 = lua.globals().get("fire_count")?;
        lua.globals().set("fire_count", n + 1)?;
        Ok(())
    })
    .unwrap()
}

fn fire_count(lua: &Lua) -> i64 {
    lua.globals().get("fire_count").unwrap()
}

#[test]
fn duplicate_registration_same_owner_same_function_fires_once() {
    // Registering the identical closure twice for one event (e.g. a named
    // local handler passed to oz.on twice) must not double-fire.
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();
    let mut bridge = LuaEventBridge::new();
    let f = counting_callback(&lua);

    bridge
        .register_for("plug".into(), &lua, "evt".into(), f.clone())
        .unwrap();
    bridge
        .register_for("plug".into(), &lua, "evt".into(), f)
        .unwrap();

    assert_eq!(bridge.callback_count(), 1, "exact duplicate is a no-op");
    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 1, "callback must fire exactly once");
}

#[test]
fn duplicate_system_registration_fires_once() {
    // Empty-owner (system) register() follows the same dedupe rule.
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();
    let mut bridge = LuaEventBridge::new();
    let f = counting_callback(&lua);

    bridge.register(&lua, "evt".into(), f.clone()).unwrap();
    bridge.register(&lua, "evt".into(), f).unwrap();

    assert_eq!(bridge.callback_count(), 1);
    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 1);
}

#[test]
fn distinct_closures_same_owner_both_fire() {
    // Two distinct closures are legitimate multiple handlers, even with
    // identical bodies.
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();
    let mut bridge = LuaEventBridge::new();

    bridge
        .register_for("plug".into(), &lua, "evt".into(), counting_callback(&lua))
        .unwrap();
    bridge
        .register_for("plug".into(), &lua, "evt".into(), counting_callback(&lua))
        .unwrap();

    assert_eq!(bridge.callback_count(), 2);
    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 2);
}

#[test]
fn same_function_different_owner_or_event_fires_per_registration() {
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();
    let mut bridge = LuaEventBridge::new();
    let f = counting_callback(&lua);

    bridge
        .register_for("plug-a".into(), &lua, "evt".into(), f.clone())
        .unwrap();
    bridge
        .register_for("plug-b".into(), &lua, "evt".into(), f.clone())
        .unwrap();
    bridge
        .register_for("plug-a".into(), &lua, "other".into(), f)
        .unwrap();

    assert_eq!(bridge.callback_count(), 3);
    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 2, "one firing per owner registration");
    bridge.fire(&lua, "other", Value::Nil).unwrap();
    assert_eq!(
        fire_count(&lua),
        3,
        "different event is its own registration"
    );
}

#[test]
fn deduped_callback_removed_by_off_for_and_can_reregister() {
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();
    let mut bridge = LuaEventBridge::new();
    let f = counting_callback(&lua);

    bridge
        .register_for("plug".into(), &lua, "evt".into(), f.clone())
        .unwrap();
    bridge
        .register_for("plug".into(), &lua, "evt".into(), f.clone())
        .unwrap();
    assert_eq!(bridge.callback_count(), 1);

    bridge.off_for("plug", "evt");
    assert_eq!(bridge.callback_count(), 0);
    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 0);

    // Dedupe is not a blacklist: after removal the same function registers
    // and fires again. remove_owner likewise clears the single entry.
    bridge
        .register_for("plug".into(), &lua, "evt".into(), f)
        .unwrap();
    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 1);
    bridge.remove_owner("plug");
    assert_eq!(bridge.callback_count(), 0);
}

#[test]
fn partial_callback_failure_still_ok_and_success_runs() {
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();
    let mut bridge = LuaEventBridge::new();
    let bad = lua
        .load("return function() error('boom') end")
        .eval::<Function>()
        .unwrap();
    let good = counting_callback(&lua);
    bridge.register(&lua, "evt".into(), bad).unwrap();
    bridge.register(&lua, "evt".into(), good).unwrap();
    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 1);
}

#[test]
fn empty_owner_removal_never_clears_system_callbacks() {
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();
    let mut bridge = LuaEventBridge::new();
    let f = counting_callback(&lua);
    bridge.register(&lua, "evt".into(), f).unwrap();
    bridge.remove_owner("");
    bridge.off_for("", "evt");
    assert_eq!(bridge.callback_count(), 1);
    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 1);
}

#[test]
fn snapshot_dispatch_ignores_mid_dispatch_register_and_remove() {
    // Snapshot semantics backing the unlocked dispatch in the plugin
    // manager: the snapshot is the dispatch list, so removing a callback
    // after snapshotting does not stop it firing this event, and a
    // callback registered after snapshotting applies next event.
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();
    let mut bridge = LuaEventBridge::new();
    let first = counting_callback(&lua);
    bridge.register(&lua, "evt".into(), first).unwrap();

    let snapshot = bridge.snapshot_callbacks(&lua, "evt");
    bridge.off("evt");
    let second = counting_callback(&lua);
    bridge.register(&lua, "evt".into(), second).unwrap();

    LuaEventBridge::fire_snapshot(&lua, "evt", snapshot, Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 1, "only the snapshotted callback fires");

    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 2, "new registration fires next event");
}

#[test]
fn fire_gives_each_callback_an_isolated_copy_of_the_event_table() {
    // A plugin mutating its event table (including nested tables and
    // injected keys) must not change what the next plugin sees, nor
    // the caller's original args table.
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();
    let mutator = lua
        .load(
            "return function(e) e.total = 999 e.nested.qty = 999 \
             e.injected = true end",
        )
        .eval::<Function>()
        .unwrap();
    let observer = lua
        .load(
            "return function(e) seen_total = e.total \
             seen_qty = e.nested.qty seen_injected = e.injected end",
        )
        .eval::<Function>()
        .unwrap();
    bridge.register(&lua, "evt".into(), mutator).unwrap();
    bridge.register(&lua, "evt".into(), observer).unwrap();

    let nested = lua.create_table().unwrap();
    nested.set("qty", 3i64).unwrap();
    let args = lua.create_table().unwrap();
    args.set("total", 42i64).unwrap();
    args.set("nested", nested).unwrap();
    bridge
        .fire(&lua, "evt", Value::Table(args.clone()))
        .unwrap();

    let globals = lua.globals();
    assert_eq!(globals.get::<i64>("seen_total").unwrap(), 42);
    assert_eq!(globals.get::<i64>("seen_qty").unwrap(), 3);
    assert!(matches!(
        globals.get::<Value>("seen_injected").unwrap(),
        Value::Nil
    ));
    assert_eq!(args.get::<i64>("total").unwrap(), 42);
    assert_eq!(
        args.get::<mlua::Table>("nested")
            .unwrap()
            .get::<i64>("qty")
            .unwrap(),
        3
    );
}

#[test]
fn clone_value_refuses_tables_beyond_the_depth_and_node_caps() {
    // The per-plugin copy is Rust-driven allocation the VM memory cap
    // does not bound, so depth and node count are capped and refused.
    let lua = make_lua();

    // Shallow nesting copies fine.
    let shallow = lua
        .load("return { a = { b = { c = 1 } } }")
        .eval::<Value>()
        .unwrap();
    assert!(clone_value(&lua, &shallow).is_ok());

    // Nesting past the depth cap is refused, not copied.
    let deep = lua
        .load(
            "local t = { leaf = 1 } for _ = 1, 12 do t = { child = t } end \
             return t",
        )
        .eval::<Value>()
        .unwrap();
    let err = clone_value(&lua, &deep).unwrap_err();
    assert!(
        err.to_string().contains("too large"),
        "depth cap must refuse, got: {err}"
    );

    // A wide table past the node cap is refused too.
    let wide = lua.create_table().unwrap();
    for i in 0..5000 {
        wide.set(i, i).unwrap();
    }
    let err = clone_value(&lua, &Value::Table(wide)).unwrap_err();
    assert!(
        err.to_string().contains("too large"),
        "node cap must refuse, got: {err}"
    );
}

#[test]
fn fire_refuses_a_cyclic_event_table_before_any_callback_runs() {
    // A self-referential event table must hit the copy cap and fail
    // the dispatch closed: no callback runs with a partial copy.
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();
    let mut bridge = LuaEventBridge::new();
    bridge
        .register(&lua, "evt".into(), counting_callback(&lua))
        .unwrap();

    let args = lua.create_table().unwrap();
    args.set("self", args.clone()).unwrap();
    let err = bridge.fire(&lua, "evt", Value::Table(args)).unwrap_err();
    assert!(
        err.to_string().contains("too large"),
        "cyclic args must be refused, got: {err}"
    );
    assert_eq!(fire_count(&lua), 0, "no callback may run");
}

#[test]
fn callback_limit_is_per_owner_across_all_events() {
    // The VM memory cap does not bound Rust-side registry growth, so
    // one plugin may hold at most 128 callbacks in total — across
    // every event, not per event. The 129th is refused and stores
    // nothing; another owner is unaffected; re-registering an exact
    // duplicate at the limit stays an idempotent no-op.
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();
    let mut first: Option<Function> = None;
    for i in 0..128 {
        let func = lua.create_function(|_, ()| Ok(())).unwrap();
        if i == 0 {
            first = Some(func.clone());
        }
        let event = if i % 2 == 0 { "evt.a" } else { "evt.b" };
        bridge
            .register_for("plug".into(), &lua, event.into(), func)
            .unwrap();
    }
    assert_eq!(bridge.callback_count(), 128);

    let extra = lua.create_function(|_, ()| Ok(())).unwrap();
    let err = bridge
        .register_for("plug".into(), &lua, "evt.c".into(), extra)
        .unwrap_err();
    assert!(
        err.to_string().contains("callback limit (128)"),
        "129th callback must be refused, got: {err}"
    );
    assert_eq!(bridge.callback_count(), 128, "refusal stores nothing");
    assert!(!bridge.has_callbacks("evt.c"));

    // Exact duplicate at the limit: dedupe runs before the cap.
    bridge
        .register_for("plug".into(), &lua, "evt.a".into(), first.unwrap())
        .unwrap();
    assert_eq!(bridge.callback_count(), 128);

    // The cap is per owner, not global.
    let other = lua.create_function(|_, ()| Ok(())).unwrap();
    bridge
        .register_for("other".into(), &lua, "evt.c".into(), other)
        .unwrap();
    assert_eq!(bridge.callback_count(), 129);
}

#[test]
fn fire_snapshot_retrieval_errors_follow_the_all_fail_contract() {
    // A callback that cannot be retrieved from the registry counts
    // as a failure of that callback: partial failure still returns
    // Ok and runs the survivors, but a snapshot where every entry
    // failed retrieval is an aggregated error naming the cause —
    // never a silent Ok that looks like a clean dispatch.
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();

    let snapshot = vec![
        Err("failed to retrieve callback for 'evt': gone".to_string()),
        Ok(counting_callback(&lua)),
    ];
    LuaEventBridge::fire_snapshot(&lua, "evt", snapshot, Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 1, "surviving callback still runs");

    let snapshot = vec![
        Err("failed to retrieve callback for 'evt': gone".to_string()),
        Err("failed to retrieve callback for 'evt': also gone".to_string()),
    ];
    let err = LuaEventBridge::fire_snapshot(&lua, "evt", snapshot, Value::Nil).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("all 2 callbacks for 'evt' failed"),
        "all-fail must aggregate, got: {msg}"
    );
    assert!(
        msg.contains("gone") && msg.contains("also gone"),
        "got: {msg}"
    );
    assert_eq!(fire_count(&lua), 1, "no callback ran");
}

#[test]
fn off_for_removing_last_callback_removes_the_event() {
    // off_for (plugin oz.off) removing an owner's sole callback
    // removes the event entry entirely, so has_callbacks/event_count
    // read empty and a later fire is a clean no-op; off_for for an
    // unknown owner or event leaves other registrations untouched.
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();
    bridge
        .register_for("plug".into(), &lua, "evt".into(), counting_callback(&lua))
        .unwrap();
    lua.globals().set("fire_count", 0i64).unwrap();

    bridge.off_for("other", "evt");
    bridge.off_for("plug", "no.such.event");
    assert!(
        bridge.has_callbacks("evt"),
        "non-matching off_for is a no-op"
    );
    assert_eq!(bridge.callback_count(), 1);

    bridge.off_for("plug", "evt");
    assert!(!bridge.has_callbacks("evt"));
    assert_eq!(bridge.event_count(), 0);
    assert_eq!(bridge.callback_count(), 0);
    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 0, "removed callback must not fire");
}

#[test]
fn clone_value_copies_raw_entries_ignoring_hostile_pairs_metamethod() {
    // The per-plugin copy iterates raw entries (lua_next), so a
    // __pairs metamethod cannot truncate, replace, or error the
    // copy: plugins receive exactly the event data that was fired,
    // and the copy carries no metatable of its own.
    let lua = make_lua();
    let tbl: mlua::Table = lua
        .load(
            "return setmetatable({ total_minor = 500 }, { __pairs = function() \
             return function() error('hostile pairs') end end })",
        )
        .eval()
        .unwrap();
    let cloned = clone_value(&lua, &Value::Table(tbl)).unwrap();
    let Value::Table(copy) = cloned else {
        panic!("clone of a table must be a table, got {cloned:?}");
    };
    assert_eq!(copy.raw_get::<i64>("total_minor").unwrap(), 500);
    assert!(
        copy.metatable().is_none(),
        "copy must not inherit the metatable"
    );
}

#[test]
fn snapshot_callbacks_from_a_foreign_vm_refuses_per_callback() {
    // Registry keys belong to the VM that created them. Snapshotting
    // against a different VM (a caller wiring bug) must surface as a
    // per-callback retrieval Err that dispatch accounts as a failure,
    // never as a panic and never as a silently empty snapshot that
    // would read as "no plugins subscribed".
    let lua_a = make_lua();
    let lua_b = make_lua();
    let mut bridge = LuaEventBridge::new();
    let func = lua_a.create_function(|_, ()| Ok(())).unwrap();
    bridge
        .register_for("plug".into(), &lua_a, "evt".into(), func)
        .unwrap();

    let foreign = bridge.snapshot_callbacks(&lua_b, "evt");
    assert_eq!(foreign.len(), 1, "snapshot must keep the callback slot");
    let err = foreign
        .into_iter()
        .next()
        .unwrap()
        .expect_err("foreign-VM retrieval must refuse");
    assert!(
        err.contains("failed to retrieve callback for 'evt'"),
        "retrieval error must name the event, got: {err}"
    );

    // Dispatching that snapshot follows the all-fail contract.
    let dispatch = LuaEventBridge::fire_snapshot(
        &lua_b,
        "evt",
        bridge.snapshot_callbacks(&lua_b, "evt"),
        Value::Nil,
    );
    let err = dispatch.expect_err("all-foreign snapshot must fail dispatch");
    assert!(
        err.to_string().contains("all 1 callbacks for 'evt' failed"),
        "got: {err}"
    );

    // The owning VM still snapshots the same registration cleanly.
    let own = bridge.snapshot_callbacks(&lua_a, "evt");
    assert_eq!(own.len(), 1);
    assert!(own[0].is_ok(), "owning-VM retrieval must succeed");
}

#[test]
fn clone_value_under_exhausted_memory_refuses_instead_of_truncating() {
    // The per-plugin event copy allocates a fresh table per level.
    // Past the memory cap the copy must Err whole; returning a
    // truncated/empty table would hand plugins silently wrong event
    // data (a sale total reading as absent) instead of a failure
    // dispatch can account.
    let lua = make_lua();
    let tbl = lua.create_table().unwrap();
    tbl.set("total_minor", 500).unwrap();

    lua.set_memory_limit(1).unwrap();
    let refused = clone_value(&lua, &Value::Table(tbl.clone()));
    assert!(
        refused.is_err(),
        "event copy past the memory cap must refuse, got: {refused:?}"
    );

    lua.set_memory_limit(0).unwrap();
    let cloned = clone_value(&lua, &Value::Table(tbl)).unwrap();
    let Value::Table(copy) = cloned else {
        panic!("clone of a table must be a table, got {cloned:?}");
    };
    assert_eq!(copy.raw_get::<i64>("total_minor").unwrap(), 500);
}

#[test]
fn fire_snapshot_error_aggregation_is_capped_but_count_stays_exact() {
    // Per-owner registration is capped, but owners are not, and a
    // snapshot may carry arbitrarily many retrieval errors: retaining
    // and joining every error string lets many failing plugins
    // amplify into unbounded Rust allocation in the aggregated
    // message. Retained detail is capped (first errors kept, the
    // rest counted as omitted); the all-fail count stays exact and
    // partial failure still returns Ok.
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();

    let snapshot: Vec<Result<Function, String>> = (0..100)
        .map(|i| Err(format!("err-{i} {}", "x".repeat(10_000))))
        .collect();
    let err = LuaEventBridge::fire_snapshot(&lua, "evt", snapshot, Value::Nil).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("all 100 callbacks for 'evt' failed"),
        "failure count must stay exact, got prefix: {}",
        &msg[..msg.len().min(120)]
    );
    assert!(msg.contains("err-0"), "first errors are retained");
    assert!(
        !msg.contains("err-99"),
        "errors past the retention cap are omitted, not joined"
    );
    assert!(
        msg.contains("84 more"),
        "omitted errors are counted, got suffix: {}",
        &msg[msg.len().saturating_sub(120)..]
    );
    assert!(
        msg.len() < 70_000,
        "aggregated message must stay bounded, got {} bytes",
        msg.len()
    );

    // The cap changes retained detail only, never accounting: many
    // failures plus one success is still a partial-failure Ok.
    let mut snapshot: Vec<Result<Function, String>> =
        (0..100).map(|i| Err(format!("err-{i}"))).collect();
    snapshot.push(Ok(counting_callback(&lua)));
    LuaEventBridge::fire_snapshot(&lua, "evt", snapshot, Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 1, "surviving callback still runs");
}

#[test]
fn fire_snapshot_single_huge_callback_error_is_truncated() {
    // One hostile callback raising a huge error string must not make
    // the aggregated Rust-side message huge either: each retained
    // error is truncated, with the truncation marked.
    let lua = make_lua();
    let bad = lua
        .load("return function() error(string.rep('y', 100000)) end")
        .eval::<Function>()
        .unwrap();
    let err = LuaEventBridge::fire_snapshot(&lua, "evt", vec![Ok(bad)], Value::Nil).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("all 1 callbacks for 'evt' failed"),
        "got prefix: {}",
        &msg[..msg.len().min(120)]
    );
    assert!(msg.contains("[truncated]"), "truncation must be marked");
    assert!(
        msg.len() < 5_000,
        "single retained error must be truncated, got {} bytes",
        msg.len()
    );

    // Truncation must land on a char boundary, never split a
    // multi-byte character (which would panic on slicing).
    let snapshot = vec![Err(format!("a{}", "\u{e9}".repeat(5_000)))];
    let err = LuaEventBridge::fire_snapshot(&lua, "evt", snapshot, Value::Nil).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("[truncated]"));
    assert!(msg.len() < 5_000, "got {} bytes", msg.len());
}

// ── Mutation-hunt pins (Coding Agent #3, 2026-12-29) ────────────────

/// The clone depth cap is exact on both arms: nesting whose
/// deepest node sits at depth 8 copies, depth 9 refuses — for a
/// deep table in value position and in key position alike. The
/// older cap test only probed far past the boundary (12 wraps),
/// so an off-by-one tightening or a key arm that forgot to count
/// depth both survived it.
#[test]
fn mutation_pin_clone_depth_cap_is_exact_for_values_and_keys() {
    let lua = make_lua();
    let wrapped = |wraps: usize| -> Value {
        lua.load(&format!(
            "local t = {{ leaf = 1 }} for _ = 1, {wraps} do t = {{ child = t }} end return t"
        ))
        .eval::<Value>()
        .unwrap()
    };

    // Value arm: 7 wraps put the leaf at depth 8 (admitted),
    // 8 wraps at depth 9 (refused).
    assert!(clone_value(&lua, &wrapped(7)).is_ok());
    assert!(clone_value(&lua, &wrapped(8)).is_err());

    // Key arm: the deep table is a key of the root, one level
    // deeper than the same table as the root value, so 6 wraps
    // (leaf at depth 8) copy and 7 wraps (depth 9) refuse.
    for (wraps, admitted) in [(6usize, true), (7, false)] {
        let root = lua.create_table().unwrap();
        root.set(wrapped(wraps), 1i64).unwrap();
        assert_eq!(
            clone_value(&lua, &Value::Table(root)).is_ok(),
            admitted,
            "key nesting with {wraps} wraps admitted must be {admitted}"
        );
    }
}

/// Retained-error truncation is exact: an error of exactly the
/// byte cap is retained whole, one byte more is truncated and
/// marked. The older truncation test only probed far past the
/// cap, so a `>=` tightening survived it.
#[test]
fn mutation_pin_callback_error_truncation_is_exact_at_the_cap() {
    let lua = make_lua();

    let snapshot = vec![Err("x".repeat(4096))];
    let err = LuaEventBridge::fire_snapshot(&lua, "evt", snapshot, Value::Nil).unwrap_err();
    let msg = err.to_string();
    assert!(
        !msg.contains("[truncated]"),
        "an error exactly at the cap must be retained whole"
    );
    assert!(
        msg.contains(&"x".repeat(4096)),
        "full error must be retained"
    );

    let snapshot = vec![Err("x".repeat(4097))];
    let err = LuaEventBridge::fire_snapshot(&lua, "evt", snapshot, Value::Nil).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("[truncated]"),
        "one byte over the cap must truncate and mark it"
    );
    assert!(
        !msg.contains(&"x".repeat(4097)),
        "the over-cap error must not be retained whole"
    );
}

/// The clone node cap is exact at its reachable boundary: a flat
/// table of 2047 entries counts 1 + 2*2047 = 4095 nodes (root plus
/// a key and a value per entry) and copies; one more entry counts
/// 4097 and refuses. The older wide-table test probed 5000 entries,
/// so loosening the cap by one node survived it. (A cap of 4095 or
/// a `>=` comparison is equivalent: every value tree counts an odd
/// number of nodes, so exactly 4096 is unreachable.)
#[test]
fn mutation_pin_clone_node_cap_is_exact_at_the_reachable_boundary() {
    let lua = make_lua();
    for (entries, admitted) in [(2047i64, true), (2048, false)] {
        let wide = lua.create_table().unwrap();
        for i in 0..entries {
            wide.set(i, i).unwrap();
        }
        assert_eq!(
            clone_value(&lua, &Value::Table(wide)).is_ok(),
            admitted,
            "{entries} entries admitted must be {admitted}"
        );
    }
}

/// Truncation retains exactly the byte cap, not one byte less, and
/// backs off to a char boundary when the cap falls inside a
/// multi-byte character. The older tests only checked the marker
/// and that the whole error was absent, so retaining cap-1 bytes
/// survived them.
#[test]
fn mutation_pin_callback_error_truncation_retains_exactly_the_cap() {
    let lua = make_lua();

    let snapshot = vec![Err("x".repeat(4097))];
    let err = LuaEventBridge::fire_snapshot(&lua, "evt", snapshot, Value::Nil).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains(&format!("{}... [truncated]", "x".repeat(4096))),
        "exactly 4096 bytes must be retained before the marker"
    );

    // 4095 ASCII bytes, then a two-byte character straddling the
    // cap: the retained prefix backs off to 4095 bytes rather than
    // splitting the character.
    let snapshot = vec![Err(format!("{}\u{e9}y", "x".repeat(4095)))];
    let err = LuaEventBridge::fire_snapshot(&lua, "evt", snapshot, Value::Nil).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains(&format!("{}... [truncated]", "x".repeat(4095))),
        "a character straddling the cap must be dropped whole"
    );
    assert!(!msg.contains('\u{e9}'), "no partial character is retained");
}

/// The omitted-errors note appears only when errors were actually
/// omitted: an all-fail dispatch within the retention cap names
/// every error and claims none omitted.
#[test]
fn mutation_pin_no_omitted_note_when_every_error_is_retained() {
    let lua = make_lua();
    let snapshot: Vec<Result<Function, String>> =
        vec![Err("first".to_string()), Err("second".to_string())];
    let err = LuaEventBridge::fire_snapshot(&lua, "evt", snapshot, Value::Nil).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("all 2 callbacks"), "count stays exact: {msg}");
    assert!(msg.contains("first") && msg.contains("second"));
    assert!(
        !msg.contains("omitted"),
        "nothing was omitted, so no omitted note: {msg}"
    );
}

// ── Mutation-hunt pins (Coding Agent #3, 2026-12-31 bridge) ───────

/// Dispatch runs in registration order, and the aggregated
/// all-fail error keeps that order. Every older multi-callback
/// test only counted firings or checked error presence, so a
/// reversed snapshot survived them all.
#[test]
fn mutation_pin_dispatch_runs_in_registration_order() {
    let lua = make_lua();
    lua.globals().set("order", "").unwrap();
    let mut bridge = LuaEventBridge::new();
    for tag in ["a", "b", "c"] {
        let func = lua
            .load(&format!("return function() order = order .. '{tag}' end"))
            .eval::<Function>()
            .unwrap();
        bridge.register(&lua, "evt".into(), func).unwrap();
    }
    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(lua.globals().get::<String>("order").unwrap(), "abc");

    let mut bridge = LuaEventBridge::new();
    for tag in ["first-err", "second-err"] {
        let func = lua
            .load(&format!("return function() error('{tag}') end"))
            .eval::<Function>()
            .unwrap();
        bridge.register(&lua, "evt".into(), func).unwrap();
    }
    let msg = bridge
        .fire(&lua, "evt", Value::Nil)
        .unwrap_err()
        .to_string();
    assert!(
        msg.find("first-err").unwrap() < msg.find("second-err").unwrap(),
        "aggregated errors must keep registration order: {msg}"
    );
}

/// Dedupe scans every registration for the event, not just the
/// first: re-registering a function whose entry sits behind
/// another callback of the same owner is still a no-op.
#[test]
fn mutation_pin_dedupe_scans_past_other_registrations() {
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();
    let mut bridge = LuaEventBridge::new();
    let first = counting_callback(&lua);
    let second = counting_callback(&lua);
    bridge
        .register_for("plug".into(), &lua, "evt".into(), first)
        .unwrap();
    bridge
        .register_for("plug".into(), &lua, "evt".into(), second.clone())
        .unwrap();
    bridge
        .register_for("plug".into(), &lua, "evt".into(), second)
        .unwrap();
    assert_eq!(bridge.callback_count(), 2, "duplicate behind another entry");
    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 2, "each callback fires exactly once");
}

/// The per-owner cap binds the system (empty) owner too — it is a
/// registry-growth bound, not a plugin-only rule — and removing
/// callbacks frees cap slots, so a plugin reload cycle
/// (remove_owner, re-register) is never refused by its own
/// previous registrations. `clear` likewise frees everything and
/// the same function may register and fire again.
#[test]
fn mutation_pin_system_owner_is_capped_and_removal_frees_slots() {
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();
    let mut bridge = LuaEventBridge::new();
    for _ in 0..128 {
        let func = lua.create_function(|_, ()| Ok(())).unwrap();
        bridge.register(&lua, "evt.a".into(), func).unwrap();
    }
    let extra = lua.create_function(|_, ()| Ok(())).unwrap();
    assert!(
        bridge.register(&lua, "evt.a".into(), extra).is_err(),
        "129th system callback must be refused"
    );
    assert_eq!(bridge.callback_count(), 128);

    bridge.off("evt.a");
    let func = counting_callback(&lua);
    bridge.register(&lua, "evt.a".into(), func.clone()).unwrap();
    bridge.clear();
    assert_eq!(bridge.callback_count(), 0);
    bridge.register(&lua, "evt.a".into(), func).unwrap();
    bridge.fire(&lua, "evt.a", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 1, "re-register after clear fires");

    // Reload cycle for a named owner at the cap.
    let mut bridge = LuaEventBridge::new();
    for i in 0..128 {
        let func = lua.create_function(|_, ()| Ok(())).unwrap();
        let event = if i % 2 == 0 { "evt.a" } else { "evt.b" };
        bridge
            .register_for("plug".into(), &lua, event.into(), func)
            .unwrap();
    }
    bridge.remove_owner("plug");
    assert_eq!(bridge.callback_count(), 0);
    let func = lua.create_function(|_, ()| Ok(())).unwrap();
    bridge
        .register_for("plug".into(), &lua, "evt.a".into(), func)
        .unwrap();
    assert_eq!(bridge.callback_count(), 1);
}

/// A clone refusal counts as a failure of every callback it
/// blocks, not just the first: dispatch must not stop accounting
/// at the first un-copyable event table, and a retrieval failure
/// alongside it is counted too.
#[test]
fn mutation_pin_clone_failure_counts_every_callback() {
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();
    let mut bridge = LuaEventBridge::new();
    bridge
        .register(&lua, "evt".into(), counting_callback(&lua))
        .unwrap();
    bridge
        .register(&lua, "evt".into(), counting_callback(&lua))
        .unwrap();
    let args = lua.create_table().unwrap();
    args.set("self", args.clone()).unwrap();
    let msg = bridge
        .fire(&lua, "evt", Value::Table(args.clone()))
        .unwrap_err()
        .to_string();
    assert!(
        msg.contains("all 2 callbacks for 'evt' failed"),
        "both callbacks must be accounted: {msg}"
    );
    assert_eq!(fire_count(&lua), 0, "no callback may run");

    let snapshot = vec![
        Err("failed to retrieve callback for 'evt': gone".to_string()),
        Ok(counting_callback(&lua)),
    ];
    let msg = LuaEventBridge::fire_snapshot(&lua, "evt", snapshot, Value::Table(args))
        .unwrap_err()
        .to_string();
    assert!(msg.contains("all 2 callbacks"), "{msg}");
    assert!(msg.contains("gone"), "retrieval error retained: {msg}");
    assert!(msg.contains("too large"), "clone error retained: {msg}");
    assert_eq!(fire_count(&lua), 0);
}

/// Owner identity is exact: owners differing only by case are
/// different owners for dedupe, `remove_owner`, and `off_for`, so
/// one plugin can never unsubscribe a case-variant of itself.
#[test]
fn mutation_pin_owner_identity_is_case_sensitive() {
    let lua = make_lua();
    lua.globals().set("fire_count", 0i64).unwrap();
    let mut bridge = LuaEventBridge::new();
    let func = counting_callback(&lua);
    bridge
        .register_for("Plug".into(), &lua, "evt".into(), func.clone())
        .unwrap();
    bridge
        .register_for("plug".into(), &lua, "evt".into(), func)
        .unwrap();
    assert_eq!(bridge.callback_count(), 2, "case variants are distinct");
    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 2);

    bridge.remove_owner("plug");
    assert_eq!(
        bridge.callback_count(),
        1,
        "only the exact owner is removed"
    );
    bridge.fire(&lua, "evt", Value::Nil).unwrap();
    assert_eq!(fire_count(&lua), 3, "case-variant owner still fires");

    bridge.off_for("PLUG", "evt");
    assert_eq!(bridge.callback_count(), 1, "off_for is exact too");
    bridge.off_for("Plug", "evt");
    assert_eq!(bridge.callback_count(), 0);
}

/// Exactly one omitted error is still reported as omitted: with
/// 17 failures the first 16 are retained and the note names the
/// single omission. The older tests probed 0 and 84 omitted, so
/// an `omitted > 1` threshold survived them.
#[test]
fn mutation_pin_exactly_one_omitted_error_is_reported() {
    let lua = make_lua();
    let snapshot: Vec<Result<Function, String>> =
        (0..17).map(|i| Err(format!("err-{i}:"))).collect();
    let msg = LuaEventBridge::fire_snapshot(&lua, "evt", snapshot, Value::Nil)
        .unwrap_err()
        .to_string();
    assert!(msg.contains("all 17 callbacks"), "{msg}");
    assert!(msg.contains("err-15:"), "16th error retained: {msg}");
    assert!(!msg.contains("err-16:"), "17th error omitted: {msg}");
    assert!(
        msg.contains("1 more error(s) omitted"),
        "single omission must be named: {msg}"
    );
}

/// Registering under an exhausted VM memory cap eventually
/// refuses and stores nothing for the refused registration,
/// instead of panicking on the registry write; registration
/// succeeds again once the cap is lifted. (The first writes may
/// fit in already-allocated registry capacity, so the pin drives
/// registrations until refusal rather than naming an exact count.)
#[test]
fn mutation_pin_register_under_exhausted_memory_refuses_and_stores_nothing() {
    let lua = make_lua();
    let mut bridge = LuaEventBridge::new();
    let funcs: Vec<Function> = (0..64)
        .map(|_| lua.create_function(|_, ()| Ok(())).unwrap())
        .collect();

    lua.set_memory_limit(1).unwrap();
    let mut refused_at = None;
    for (i, func) in funcs.iter().enumerate() {
        if bridge
            .register_for(format!("owner-{i}"), &lua, "evt".into(), func.clone())
            .is_err()
        {
            refused_at = Some(i);
            break;
        }
    }
    let refused_at = refused_at.expect("registry growth past the cap must refuse");
    assert_eq!(
        bridge.callback_count(),
        refused_at,
        "the refused registration stores nothing"
    );

    lua.set_memory_limit(0).unwrap();
    bridge
        .register_for(
            format!("owner-{refused_at}"),
            &lua,
            "evt".into(),
            funcs[refused_at].clone(),
        )
        .unwrap();
    assert_eq!(bridge.callback_count(), refused_at + 1);
}

/// The clone preserves every key type as itself (integer, string,
/// and boolean keys that spell alike stay distinct entries),
/// copies scalar values exactly, shares function values by
/// identity (capabilities, not data), and drops metatables at
/// every level so an `__index` ghost key never materialises.
#[test]
fn mutation_pin_clone_preserves_key_types_and_drops_nested_metatables() {
    let lua = make_lua();
    let tbl: mlua::Table = lua
        .load(
            "return { [1] = 'int', ['1'] = 'str', [true] = 'bool', \
             ratio = 1.5, neg = -7, \
             nested = setmetatable({ x = 1 }, \
               { __index = function() return 'ghost' end }) }",
        )
        .eval()
        .unwrap();
    let orig_fn = lua.create_function(|_, ()| Ok(())).unwrap();
    tbl.set("fn", orig_fn.clone()).unwrap();
    let key_tbl = lua.create_table().unwrap();
    key_tbl.set("marker", "tkey").unwrap();
    tbl.set(key_tbl, "table-key").unwrap();

    let cloned = clone_value(&lua, &Value::Table(tbl)).unwrap();
    let Value::Table(copy) = cloned else {
        panic!("clone of a table must be a table, got {cloned:?}");
    };
    assert_eq!(copy.raw_get::<String>(1i64).unwrap(), "int");
    assert_eq!(copy.raw_get::<String>("1").unwrap(), "str");
    assert_eq!(copy.raw_get::<String>(true).unwrap(), "bool");
    assert_eq!(copy.raw_get::<f64>("ratio").unwrap(), 1.5);
    assert_eq!(copy.raw_get::<i64>("neg").unwrap(), -7);
    assert_eq!(
        copy.raw_get::<Function>("fn").unwrap(),
        orig_fn,
        "function values are shared by identity"
    );
    let nested: mlua::Table = copy.raw_get("nested").unwrap();
    assert!(nested.metatable().is_none(), "nested metatable dropped");
    assert!(matches!(
        nested.raw_get::<Value>("missing").unwrap(),
        Value::Nil
    ));
    let mut table_key_value = None;
    for pair in copy.clone().pairs::<Value, Value>() {
        let (k, v) = pair.unwrap();
        if let Value::Table(k) = k {
            assert_eq!(k.raw_get::<String>("marker").unwrap(), "tkey");
            table_key_value = Some(v);
        }
    }
    assert!(matches!(
        table_key_value,
        Some(Value::String(ref s)) if s.to_str().unwrap() == "table-key"
    ));
}

/// A shared subtable is copied (and node-counted) per occurrence:
/// aliasing cannot amplify one small table into an unbounded
/// per-plugin copy past the node cap, and within the cap each
/// occurrence is an independent copy.
#[test]
fn mutation_pin_clone_refuses_shared_subtable_amplification() {
    let lua = make_lua();
    let shared = lua.create_table().unwrap();
    for i in 0..100i64 {
        shared.set(i, i).unwrap();
    }

    let wide = lua.create_table().unwrap();
    for i in 0..30i64 {
        wide.set(i, shared.clone()).unwrap();
    }
    assert!(
        clone_value(&lua, &Value::Table(wide)).is_err(),
        "30 occurrences of a 100-entry table exceed the node cap"
    );

    let narrow = lua.create_table().unwrap();
    for i in 0..10i64 {
        narrow.set(i, shared.clone()).unwrap();
    }
    let cloned = clone_value(&lua, &Value::Table(narrow)).unwrap();
    let Value::Table(copy) = cloned else {
        panic!("clone of a table must be a table, got {cloned:?}");
    };
    let first: mlua::Table = copy.raw_get(0i64).unwrap();
    first.set(0i64, 999i64).unwrap();
    let second: mlua::Table = copy.raw_get(1i64).unwrap();
    assert_eq!(
        second.raw_get::<i64>(0i64).unwrap(),
        0,
        "occurrences are independent copies"
    );
    assert_eq!(
        shared.raw_get::<i64>(0i64).unwrap(),
        0,
        "the original is untouched"
    );
}
