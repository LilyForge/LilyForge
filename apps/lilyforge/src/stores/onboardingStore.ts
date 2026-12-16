// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The first-run route's own state.
 *
 * # Optional and resumable, which is a state question
 *
 * The design requires the route be both. "Optional" is `skip`, which records that this user has seen it
 * and never opens it unasked again. "Resumable" is that the current step lives here rather than in
 * the dialog's own state, so closing the dialog and reopening it — or opening it again from the
 * command — continues where it was rather than starting over.
 *
 * # It records nothing about *progress*
 *
 * Every step's completion is read live from the store that owns that fact: whether a toolchain
 * resolved, whether a project is open, whether targets exist, whether a build has run. A wizard
 * that kept its own copy of "step 2 is done" would be a second source of truth that goes stale the
 * moment the user does the same thing outside it — which, since every step is an ordinary command,
 * is exactly what an experienced user will do.
 */

import { create } from 'zustand';

/** The five steps the design names, in order. */
export const ONBOARDING_STEPS = ['toolchain', 'project', 'targets', 'profile', 'build'] as const;

export type OnboardingStep = (typeof ONBOARDING_STEPS)[number];

export interface OnboardingStore {
  isOpen: boolean;
  step: OnboardingStep;
  open: (step?: OnboardingStep) => void;
  close: () => void;
  goTo: (step: OnboardingStep) => void;
  /** Move to the next step, stopping at the last — there is no wrap-around, because the last step
   * is "you are done" rather than a cycle. */
  next: () => void;
}

export const useOnboardingStore = create<OnboardingStore>((set, get) => ({
  isOpen: false,
  step: 'toolchain',

  open: (step) => {
    set({ isOpen: true, ...(step ? { step } : {}) });
  },

  close: () => {
    set({ isOpen: false });
  },

  goTo: (step) => {
    set({ step });
  },

  next: () => {
    const index = ONBOARDING_STEPS.indexOf(get().step);
    const following = ONBOARDING_STEPS[Math.min(index + 1, ONBOARDING_STEPS.length - 1)];
    if (following) {
      set({ step: following });
    }
  },
}));
