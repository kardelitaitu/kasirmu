//! Unit tests for the daemon health registry.
//!
//! These cover the registry as a value: transitions, the dead-set
//! definition, and the one-shot-is-not-a-failure rule. The watchdog
//! integration — that a real panicking task actually lands here — lives in
//! `startup_tests.rs`, because it needs the spawn harness.

use super::*;

#[test]
fn a_registered_daemon_starts_running() {
    let r = DaemonRegistry::new();
    r.register("a".into());
    assert_eq!(r.state("a"), DaemonState::Running);
    assert!(r.dead().is_empty(), "a running daemon is not dead");
}

#[test]
fn an_unregistered_name_reads_as_unknown() {
    let r = DaemonRegistry::new();
    assert_eq!(r.state("never-spawned"), DaemonState::Unknown);
}

#[test]
fn a_panicked_daemon_is_dead() {
    let r = DaemonRegistry::new();
    r.register("a".into());
    r.record("a", DaemonState::Panicked);
    assert_eq!(r.state("a"), DaemonState::Panicked);
    assert_eq!(r.dead(), vec!["a".to_string()]);
    assert!(r.has_dead_daemon());
}

#[test]
fn a_daemon_that_returned_is_dead_because_a_daemon_must_not_return() {
    let r = DaemonRegistry::new();
    r.register("a".into());
    r.record("a", DaemonState::ExitedUnexpectedly);
    assert_eq!(r.dead(), vec!["a".to_string()]);
}

#[test]
fn a_finished_one_shot_is_not_dead() {
    let r = DaemonRegistry::new();
    r.register_named("boot", DaemonKind::OneShot);
    r.record("boot", DaemonState::Completed);
    assert!(
        r.dead().is_empty(),
        "a one-shot that finished its work is success, not a failure"
    );
}

#[test]
fn a_panicked_one_shot_is_also_dead() {
    // The distinction the kind carries: a one-shot that *panics* is as much
    // a failure as a daemon that panics — only a normal return is success.
    let r = DaemonRegistry::new();
    r.register_named("boot", DaemonKind::OneShot);
    r.record("boot", DaemonState::Panicked);
    assert_eq!(r.dead(), vec!["boot".to_string()]);
}

#[test]
fn recording_a_state_for_an_unregistered_task_still_surfaces_it() {
    // A task that died without being registered is exactly the gap worth
    // seeing; dropping it would reintroduce the silence this module removes.
    let r = DaemonRegistry::new();
    r.record("ghost", DaemonState::Panicked);
    assert_eq!(r.state("ghost"), DaemonState::Panicked);
    assert_eq!(r.dead(), vec!["ghost".to_string()]);
}

#[test]
fn stale_exit_from_previous_generation_must_not_kill_restarted_daemon() {
    let r = DaemonRegistry::new();
    let first_generation = r.register_named("rate-sync", DaemonKind::Daemon);
    // The first generation exits after a restart has already registered the
    // replacement. Its delayed watchdog callback must not overwrite generation 2.
    r.register_named("rate-sync", DaemonKind::Daemon);
    r.record_generation(
        "rate-sync",
        first_generation,
        DaemonState::ExitedUnexpectedly,
    );
    assert_eq!(
        r.state("rate-sync"),
        DaemonState::Running,
        "a stale callback from generation 1 marked the replacement dead"
    );
}

#[test]
fn re_registering_a_name_resets_it_to_running() {
    // What a manual restart of a named task means.
    let r = DaemonRegistry::new();
    r.register("a".into());
    r.record("a", DaemonState::Panicked);
    assert!(r.has_dead_daemon());
    r.register("a".into());
    assert_eq!(r.state("a"), DaemonState::Running);
    assert!(!r.has_dead_daemon());
}

#[test]
fn dead_is_sorted_and_snapshot_is_stable() {
    let r = DaemonRegistry::new();
    for n in ["zeta", "alpha", "mid"] {
        r.register(n.into());
        r.record(n, DaemonState::Panicked);
    }
    assert_eq!(r.dead(), vec!["alpha", "mid", "zeta"]);
    let snapshot = r.snapshot();
    let names: Vec<&str> = snapshot.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["alpha", "mid", "zeta"]);
}

#[test]
fn the_registry_is_shared_by_clone_not_copied() {
    // The shells hold one registry and hand clones to each spawn; a clone
    // that did not share state would make the feature silently useless.
    let r = DaemonRegistry::new();
    let clone = r.clone();
    clone.register("a".into());
    assert_eq!(r.state("a"), DaemonState::Running);
    r.record("a", DaemonState::Panicked);
    assert_eq!(clone.state("a"), DaemonState::Panicked);
}

#[test]
fn register_is_the_daemon_kind_not_a_one_shot() {
    // The convenience wrapper must register DaemonKind::Daemon: kind is
    // what makes a normal return a failure, so a wrapper that quietly
    // registered a one-shot would make an exited daemon look healthy.
    let r = DaemonRegistry::new();
    r.register("a".into());
    let snapshot = r.snapshot();
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot[0].name, "a");
    assert_eq!(snapshot[0].kind, DaemonKind::Daemon);
    assert_eq!(snapshot[0].state, DaemonState::Running);
    r.record("a", DaemonState::ExitedUnexpectedly);
    assert_eq!(r.dead(), vec!["a".to_string()]);
}

#[test]
fn has_dead_daemon_is_false_until_something_actually_dies() {
    let r = DaemonRegistry::default();
    assert!(!r.has_dead_daemon(), "an empty registry has no dead daemon");
    assert_eq!(r.dead(), [] as [std::string::String; 0]);
    assert!(r.snapshot().is_empty());
    r.register("a".into());
    assert!(!r.has_dead_daemon(), "a running daemon is not dead");
    r.register_named("boot", DaemonKind::OneShot);
    r.record("boot", DaemonState::Completed);
    assert!(
        !r.has_dead_daemon(),
        "a completed one-shot is not a dead daemon"
    );
    r.record("a", DaemonState::Panicked);
    assert!(r.has_dead_daemon());
}

#[test]
fn a_one_shot_that_exited_unexpectedly_is_not_dead() {
    // Only Panicked condemns a one-shot; ExitedUnexpectedly condemns a
    // daemon, because a daemon is defined by not returning. A one-shot
    // returning — however the watchdog labelled it — is not in the
    // dead set, though its recorded state is still readable.
    let r = DaemonRegistry::new();
    r.register_named("boot", DaemonKind::OneShot);
    r.record("boot", DaemonState::ExitedUnexpectedly);
    assert_eq!(r.state("boot"), DaemonState::ExitedUnexpectedly);
    assert_eq!(r.dead(), [] as [std::string::String; 0]);
    assert!(!r.has_dead_daemon());
}

#[test]
fn re_registering_with_a_different_kind_replaces_kind_and_state() {
    // Re-registration is a restart: the new kind governs from then on,
    // and the old terminal state must not leak into the new entry.
    let r = DaemonRegistry::new();
    r.register_named("task", DaemonKind::OneShot);
    r.record("task", DaemonState::Completed);
    r.register_named("task", DaemonKind::Daemon);
    let snapshot = r.snapshot();
    assert_eq!(snapshot.len(), 1, "re-register replaces, never duplicates");
    assert_eq!(snapshot[0].kind, DaemonKind::Daemon);
    assert_eq!(snapshot[0].state, DaemonState::Running);
    r.record("task", DaemonState::ExitedUnexpectedly);
    assert_eq!(
        r.dead(),
        vec!["task".to_string()],
        "as a daemon, returning is now a failure"
    );

    r.register_named("task", DaemonKind::OneShot);
    assert_eq!(r.state("task"), DaemonState::Running);
    assert!(!r.has_dead_daemon(), "the restart cleared the death");
    r.record("task", DaemonState::Completed);
    assert_eq!(r.dead(), [] as [std::string::String; 0]);
}

#[test]
fn recording_an_exit_for_an_unregistered_task_defaults_it_to_a_daemon() {
    // The unregistered-record path invents the entry; its kind decides
    // whether an exit counts as death. Defaulting to Daemon means an
    // undeclared task that returns is surfaced, not excused as a
    // one-shot that finished.
    let r = DaemonRegistry::new();
    r.record("ghost", DaemonState::ExitedUnexpectedly);
    let snapshot = r.snapshot();
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot[0].kind, DaemonKind::Daemon);
    assert_eq!(r.dead(), vec!["ghost".to_string()]);
    assert!(r.has_dead_daemon());
}

/// Poison the entries lock the way a panic while holding it would.
fn poison_entries(r: &DaemonRegistry) {
    let entries = r.entries.clone();
    let joined = std::thread::spawn(move || {
        let _guard = entries.lock().expect("lock before poisoning");
        panic!("deliberate poison for the registry tests");
    })
    .join();
    assert!(joined.is_err(), "the poisoning thread must have panicked");
    assert!(r.entries.lock().is_err(), "the lock must now be poisoned");
}

#[test]
fn a_poisoned_registry_reads_unknown_and_empty() {
    // KNOWN FAIL-OPEN, pinned pending an owner decision: on a poisoned
    // lock, state() reads Unknown and dead()/snapshot() read empty, so
    // has_dead_daemon() reports false even though a daemon had died
    // before the poison — the exact silence this module exists to
    // remove. The lock is only ever held for map operations with no
    // panic path, so poison should be unreachable in practice; whether
    // dead() should fail closed instead is a design call, not something
    // to change on speculation. If that call is made, this test is the
    // one to flip.
    let r = DaemonRegistry::new();
    r.register("a".into());
    r.record("a", DaemonState::Panicked);
    assert_eq!(r.dead(), vec!["a".to_string()], "dead before the poison");

    poison_entries(&r);

    assert_eq!(r.state("a"), DaemonState::Unknown);
    assert_eq!(r.dead(), [] as [std::string::String; 0]);
    assert!(r.snapshot().is_empty());
    assert!(!r.has_dead_daemon());
}

#[test]
fn writes_to_a_poisoned_registry_are_noops_not_panics() {
    // Whatever the fail-open question above, a poisoned registry must
    // never take the watchdog down with it: every write path swallows
    // the poison and returns.
    let r = DaemonRegistry::new();
    poison_entries(&r);
    r.register_named("a", DaemonKind::Daemon);
    r.register("b".into());
    r.record("a", DaemonState::Panicked);
    assert_eq!(r.state("a"), DaemonState::Unknown);
    assert_eq!(r.state("b"), DaemonState::Unknown);
    assert!(r.snapshot().is_empty());
}

#[test]
fn the_dead_set_is_exactly_the_three_fatal_kind_state_pairs() {
    // Exhaustive kind x state matrix: death is a daemon that panicked or
    // returned, or a one-shot that panicked — nothing else. In particular
    // a daemon recorded Completed is not dead (Completed is the one-shot
    // success state; the watchdog never writes it for a daemon, and if a
    // future caller does, it must not read as a death), and neither
    // Running nor Unknown condemns either kind.
    let states = [
        DaemonState::Running,
        DaemonState::Panicked,
        DaemonState::ExitedUnexpectedly,
        DaemonState::Completed,
        DaemonState::Unknown,
    ];
    for kind in [DaemonKind::Daemon, DaemonKind::OneShot] {
        for state in states {
            let r = DaemonRegistry::new();
            r.register_named("task", kind);
            r.record("task", state);
            let fatal = matches!(
                (kind, state),
                (DaemonKind::Daemon, DaemonState::Panicked)
                    | (DaemonKind::Daemon, DaemonState::ExitedUnexpectedly)
                    | (DaemonKind::OneShot, DaemonState::Panicked)
            );
            assert_eq!(
                r.dead(),
                if fatal {
                    vec!["task".to_string()]
                } else {
                    Vec::new()
                },
                "{kind:?} in {state:?}"
            );
            assert_eq!(r.has_dead_daemon(), fatal, "{kind:?} in {state:?}");
        }
    }
}
