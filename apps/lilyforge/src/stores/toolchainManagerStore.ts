// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The LilyPond Toolchain Manager's state.
 *
 * # Why a second toolchain store
 *
 * `toolchainStore.ts` answers one question — *which LilyPond is active?* — for the status bar, and
 * it is deliberately tiny. This one answers everything else: what is installed, what was refused
 * and why, what a user named and did not get, what they registered, and which installation a build
 * would choose and why. Folding the two together would make every status-bar render pay for an
 * inventory nobody is looking at.
 *
 * # Every mutation re-reads
 *
 * Register, forget, label, bind, unbind and rescan all answer with the **new inventory**, so this
 * store never patches its own copy and never renders a list that disagrees with the backend. That
 * is also why `summary` exists: the backend says what happened in one sentence, and the dialog
 * shows that sentence rather than composing its own from a request it made.
 */

import { create } from 'zustand';
import type {
  toolchainInventory,
  toolchainMutationResult,
  toolchainResolution,
} from '@lilyforge/lilybridge-client';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';

import type { BridgeClient } from '../bridge/client.js';
import { useToolchainStore } from './toolchainStore.js';

/** Which installation, and which scope, a contextual entry point preselected. */
export interface ToolchainManagerFocus {
  /** Preselect this installation's row. */
  binary?: string;
  /** Preselect this scope in the binding controls. */
  scope?: toolchainInventory.BindingScopeDto;
  /** Bind for this target rather than the whole project, when `scope` is `target`. */
  target?: string;
}

export interface ToolchainManagerStore {
  isOpen: boolean;
  focus: ToolchainManagerFocus;
  status: 'idle' | 'loading' | 'loaded' | 'error';
  /** `true` while a rescan, registration or binding write is in flight. */
  busy: boolean;
  inventory: toolchainInventory.ToolchainInventoryDto | null;
  registrations: toolchainMutationResult.ToolchainRegistrationDto[];
  /** The **Why this LilyPond?** chain for the current project or target. */
  resolution: toolchainResolution.ToolchainResolutionDto | null;
  /** What the last mutation did, in one sentence, from the backend. */
  summary: string | null;
  error: BridgeRequestError | null;

  /** Open the manager, optionally preselecting an installation or a scope. Every contextual entry
   * point — the status bar, the Build Manager, an empty state, onboarding — goes through this, so
   * all of them open the same model rather than a partial dialog of their own. */
  open: (focus?: ToolchainManagerFocus) => void;
  close: () => void;
  setFocus: (focus: ToolchainManagerFocus) => void;

  load: (client: BridgeClient, target?: string) => Promise<void>;
  rescan: (client: BridgeClient) => Promise<void>;
  register: (client: BridgeClient, path: string, label?: string) => Promise<void>;
  forget: (client: BridgeClient, binary: string) => Promise<void>;
  label: (client: BridgeClient, binary: string, label: string | null) => Promise<void>;
  validate: (client: BridgeClient, binary: string) => Promise<void>;
  bind: (
    client: BridgeClient,
    scope: toolchainInventory.BindingScopeDto,
    binary: string,
    target?: string,
  ) => Promise<void>;
  unbind: (
    client: BridgeClient,
    scope: toolchainInventory.BindingScopeDto,
    target?: string,
  ) => Promise<void>;
  reset: () => void;
}

/** Whether this machine has a usable LilyPond at all — the zero-toolchain state.
 * `null` inventory means "not asked yet", which is not the same answer. */
export function hasNoToolchain(store: Pick<ToolchainManagerStore, 'inventory'>): boolean {
  return store.inventory !== null && store.inventory.toolchains.length === 0;
}

export const useToolchainManagerStore = create<ToolchainManagerStore>((set, get) => {
  /** Apply a mutation result: the whole new inventory, the registrations, and what happened. */
  function absorb(result: toolchainMutationResult.ToolchainMutationResultDto): void {
    set({
      inventory: result.inventory,
      registrations: result.registrations,
      summary: result.summary,
      busy: false,
      status: 'loaded',
      error: null,
    });
  }

  /** Run one mutating call, keeping `busy` honest whether it succeeds or fails. */
  async function mutate(
    method: string,
    params: unknown,
    client: BridgeClient,
  ): Promise<void> {
    set({ busy: true, error: null, summary: null });
    try {
      const result = await client.request<
        unknown,
        toolchainMutationResult.ToolchainMutationResultDto
      >(method, params);
      absorb(result);
      // The resolution depends on the bindings and on what is installed, so both change here.
      await get().load(client, get().focus.target);
      // The status bar names the active toolchain from its own store, which otherwise loads only
      // at startup: without this it keeps saying "No LilyPond found" after one has been added.
      void useToolchainStore.getState().load(client);
    } catch (error) {
      set({ busy: false, error: error instanceof BridgeRequestError ? error : null });
    }
  }

  return {
    isOpen: false,
    focus: {},
    status: 'idle',
    busy: false,
    inventory: null,
    registrations: [],
    resolution: null,
    summary: null,
    error: null,

    open: (focus = {}) => { set({ isOpen: true, focus }); },
    close: () => { set({ isOpen: false, summary: null }); },
    setFocus: (focus) => { set({ focus }); },

    load: async (client, target) => {
      set({ status: get().status === 'idle' ? 'loading' : get().status, error: null });
      try {
        // Two requests rather than one combined method: the inventory is about the machine and the
        // resolution is about this project, they change for different reasons, and a client that
        // only wants one should not pay for both.
        const [inventory, resolution] = await Promise.all([
          client.request<undefined, toolchainInventory.ToolchainInventoryDto>(
            'toolchain/inventory',
            undefined,
          ),
          client.request<
            { target?: string },
            toolchainResolution.ToolchainResolutionDto
          >('toolchain/resolve', target === undefined ? {} : { target }),
        ]);
        set({ status: 'loaded', inventory, resolution });
      } catch (error) {
        set({ status: 'error', error: error instanceof BridgeRequestError ? error : null });
      }
    },

    rescan: async (client) => { await mutate('toolchain/rescan', undefined, client); },
    register: async (client, path, label) => {
      await mutate('toolchain/register', { path, label }, client);
    },
    forget: async (client, binary) => {
      await mutate('toolchain/forget', { binary }, client);
    },
    label: async (client, binary, label) => {
      await mutate('toolchain/label', { binary, label: label ?? undefined }, client);
    },
    validate: async (client, binary) => {
      await mutate('toolchain/validate', { binary }, client);
    },
    bind: async (client, scope, binary, target) => {
      await mutate('toolchain/bind', { scope, binary, target }, client);
    },
    unbind: async (client, scope, target) => {
      await mutate('toolchain/unbind', { scope, target }, client);
    },

    reset: () => {
      set({
        isOpen: false,
        focus: {},
        status: 'idle',
        busy: false,
        inventory: null,
        registrations: [],
        resolution: null,
        summary: null,
        error: null,
      });
    },
  };
});
