/**
 * Contract-test harness for the `loggedInvoke` boundary.
 *
 * tauri-specta rc.29 generated commands forward an optional InvokeOptions
 * argument, so a generated call reaches `loggedInvoke` as
 * `(cmd, args, undefined)` where the hand-written wrapper it replaced sent
 * `(cmd, args)`. Contract suites assert the wire pair — command name plus
 * argument object — and `toHaveBeenCalledWith` treats the extra trailing
 * `undefined` as a different call, which turned one generator change into
 * 117 failures across the contract files.
 *
 * `trimTrailingUndefinedOptions` normalises exactly that artefact and
 * nothing else:
 *   - only a trailing `undefined` in the OPTIONS position (3rd argument
 *     onward) is dropped, so a call that really passes options still
 *     reaches the mock with them and still fails a two-argument assertion;
 *   - a second-argument `undefined` is preserved, because for a no-args
 *     command `(cmd, undefined)` is the wire shape suites pin;
 *   - command name and argument object are forwarded untouched, so the
 *     assertions stay exact about everything that crosses IPC.
 *
 * Suites that deliberately pin the full arity including the trailing
 * `undefined` (api-audit-contract, api-currency-contract) do not use this
 * helper; they assert the raw tuple with `toStrictEqual`.
 */
export function trimTrailingUndefinedOptions(args: unknown[]): unknown[] {
  return args.length > 2 && args[args.length - 1] === undefined
    ? args.slice(0, -1)
    : args;
}
