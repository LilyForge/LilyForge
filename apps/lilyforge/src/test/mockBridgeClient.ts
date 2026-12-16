// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one shared bridge-mocking
 * convention this codebase now has, factored out of the pattern every `*.test.ts` file previously
 * hand-rolled on its own (a local `mockClient()` closing over one `vi.fn()`, e.g.
 * `trace/traceActions.test.ts`). Deliberately framework-agnostic — no `vi` import — so the exact
 * same module backs both Vitest component tests and the Playwright visual-regression harness
 * (`test/harness/`), which runs in a real browser page with no Vitest runtime at all.
 *
 * The shell's own convention (repeated at every `useBridgeClient()` call
 * site) is that app code only ever calls `BridgeClient.request()` — `requestCancellable()` and
 * `onEvent()` exist for the few callers that need them, both stubbed here to a harmless no-op
 * default a scenario can override. This mock is a structural stand-in
 * (`{ request, ... } as unknown as BridgeClient`), the same cast every existing test already
 * uses — never a real `BridgeClient` wired to a fake `Sender`, which would add a second thing
 * (message framing) this module has no reason to also fake.
 */

import { BridgeRequestError, type BridgeClient } from '@lilyforge/lilybridge-client';

export type MockBridgeHandler = (params: unknown) => unknown;

/** Method name → response (or handler function, for a response that depends on `params` or that
 * must reject). A method with no matching handler rejects with `method-not-found` — the same
 * shape a real, un-implemented method rejects with — so a scenario that forgot to mock a call
 * fails loudly and legibly instead of hanging. */
export type MockBridgeHandlers = Record<string, unknown>;

function isHandlerFunction(value: unknown): value is MockBridgeHandler {
  return typeof value === 'function';
}

/** A real `BridgeRequestError` instance — not a plain object shaped like one — so
 * `error instanceof BridgeRequestError` (`trust/isTrustRefusal.ts` and every other app-level
 * catch block that distinguishes bridge failures from other errors) behaves identically against
 * a mocked rejection and a real one. */
function methodNotFoundError(method: string): BridgeRequestError {
  return new BridgeRequestError({
    code: 'method-not-found',
    domain: undefined,
    message: `mockBridgeClient: no handler registered for "${method}"`,
  });
}

/**
 * A mock `BridgeClient` that answers `request(method, params)` from a fixed table of canned
 * responses. Call again with a different `handlers` object for a different scenario — this
 * module never keeps state of its own between calls.
 */
export function createMockBridgeClient(handlers: MockBridgeHandlers = {}): BridgeClient {
  const request = async (method: string, params: unknown): Promise<unknown> => {
    if (!(method in handlers)) {
      throw methodNotFoundError(method);
    }
    const entry = handlers[method];
    return await (isHandlerFunction(entry) ? entry(params) : entry);
  };

  const requestCancellable = (method: string, params: unknown) => ({
    id: 0,
    result: request(method, params),
    cancel: () => {
      /* no in-flight request to cancel — every mocked response settles synchronously-ish */
    },
  });

  return {
    request,
    requestCancellable,
    onEvent: () => () => {
      /* no-op unsubscribe */
    },
    cancel: () => {
      /* no-op — see requestCancellable's own note */
    },
  } as unknown as BridgeClient;
}
