// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A keybinding is stored as a normalized, platform-neutral string — `"mod+shift+p"` — mirroring
 * VS Code's own `mod` convention (Ctrl on Windows/Linux, Cmd on macOS), so one stored value works
 * on every platform this application ships for, and only *display* needs to know which platform
 * it is.
 */

const MODIFIER_KEYS = new Set(['control', 'meta', 'alt', 'shift']);

/** Normalize a `keydown` event into a stored keybinding string, or `null` if the key pressed is
 * itself only a modifier (nothing to bind yet — the user is still holding it down). */
export function normalizeKeyEvent(event: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey'>): string | null {
  const key = event.key.toLowerCase();
  if (MODIFIER_KEYS.has(key)) {
    return null;
  }
  const parts: string[] = [];
  if (event.ctrlKey || event.metaKey) {
    parts.push('mod');
  }
  if (event.altKey) {
    parts.push('alt');
  }
  if (event.shiftKey) {
    parts.push('shift');
  }
  parts.push(key === ' ' ? 'space' : key);
  return parts.join('+');
}

function isApplePlatform(): boolean {
  if (typeof navigator === 'undefined') {
    return false;
  }
  // `navigator.platform` is deprecated (and `userAgentData` is not available in every browser
  // this app's `webview` targets ship); `userAgent` is the one signal both stable and universal.
  return /mac|iphone|ipad/i.test(navigator.userAgent);
}

const DISPLAY_LABELS: Record<string, { mac: string; other: string }> = {
  mod: { mac: '⌘', other: 'Ctrl' },
  alt: { mac: '⌥', other: 'Alt' },
  shift: { mac: '⇧', other: 'Shift' },
  space: { mac: 'Space', other: 'Space' },
  arrowup: { mac: '↑', other: 'Up' },
  arrowdown: { mac: '↓', other: 'Down' },
  arrowleft: { mac: '←', other: 'Left' },
  arrowright: { mac: '→', other: 'Right' },
};

/** Render a stored keybinding string for display, e.g. `"mod+shift+p"` → `"⌘⇧P"` on macOS or
 * `"Ctrl+Shift+P"` elsewhere. */
export function displayKeybinding(binding: string): string {
  const mac = isApplePlatform();
  const parts = binding.split('+').map((part) => {
    const label = DISPLAY_LABELS[part];
    if (label) {
      return mac ? label.mac : label.other;
    }
    return part.length === 1 ? part.toUpperCase() : part.charAt(0).toUpperCase() + part.slice(1);
  });
  return mac ? parts.join('') : parts.join('+');
}
