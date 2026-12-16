// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it } from 'vitest';

import { ONBOARDING_STEPS, useOnboardingStore } from './onboardingStore.js';

describe('onboardingStore', () => {
  beforeEach(() => {
    useOnboardingStore.setState({ isOpen: false, step: 'toolchain' });
  });

  it('names the five steps the design lists, in order', () => {
    expect([...ONBOARDING_STEPS]).toEqual(['toolchain', 'project', 'targets', 'profile', 'build']);
  });

  it('is resumable: reopening continues where it was, not at the start', () => {
    useOnboardingStore.getState().goTo('profile');
    useOnboardingStore.getState().close();
    useOnboardingStore.getState().open();
    expect(useOnboardingStore.getState().step).toBe('profile');
    expect(useOnboardingStore.getState().isOpen).toBe(true);
  });

  it('opens at a named step when a caller asks for one', () => {
    useOnboardingStore.getState().open('build');
    expect(useOnboardingStore.getState().step).toBe('build');
  });

  it('advances one step at a time and stops at the last', () => {
    for (const expected of ONBOARDING_STEPS.slice(1)) {
      useOnboardingStore.getState().next();
      expect(useOnboardingStore.getState().step).toBe(expected);
    }
    // The last step is "you are done", not a cycle back to the first.
    useOnboardingStore.getState().next();
    expect(useOnboardingStore.getState().step).toBe('build');
  });
});
