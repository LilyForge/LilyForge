// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Which build's log the Output panel is showing, when it is not simply showing the newest.
 *
 * # Why this exists
 *
 * The Output panel has always shown the running build, or the most recent finished one — which is
 * right when the question is "what is happening now" and wrong when it is "why does *this* file
 * look like that". An artifact row names the build that produced it, and that build is usually not
 * the newest; without somewhere to say which one to show, a "build log" link from a row could only
 * ever open the log of a different build.
 *
 * `null` is the default and means *follow the newest*, which is what the panel did before and what
 * it goes back to as soon as the user asks it to.
 */

import { create } from 'zustand';

export interface OutputUiStore {
  /** The build whose log to show, or `null` to follow the newest. */
  pinnedBuildId: string | null;
  show: (buildId: string) => void;
  clear: () => void;
}

export const useOutputUiStore = create<OutputUiStore>((set) => ({
  pinnedBuildId: null,
  show: (buildId) => { set({ pinnedBuildId: buildId }); },
  clear: () => { set({ pinnedBuildId: null }); },
}));
