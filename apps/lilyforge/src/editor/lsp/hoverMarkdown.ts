// SPDX-License-Identifier: GPL-3.0-or-later

import type { IMarkdownString } from 'monaco-editor';
import type { Hover } from 'vscode-languageserver-protocol';
import { CONTEXTUAL_HELP_COMMAND, contextualHelpTargetFromUri } from '../../docs/contextualHelp.js';

/** Monaco sanitises custom URI schemes in Markdown. Translate only validated local help targets
 * to its supported command links, trusting only the already-registered documentation command. */
export function hoverMarkdown(contents: Hover['contents']): IMarkdownString[] {
  const entries = Array.isArray(contents) ? contents : [contents];
  return entries.map((entry) => {
    const value = typeof entry === 'string' ? entry : entry.value;
    const rendered = value.replace(/\]\((lilyforge-help:[^\s)]+)\)/g, (original: string, uri: string) => {
      const target = contextualHelpTargetFromUri(uri);
      if (!target) return original;
      return `](command:${CONTEXTUAL_HELP_COMMAND}?${encodeURIComponent(JSON.stringify([target]))})`;
    });
    return {
      value: rendered,
      ...(rendered !== value ? { isTrusted: { enabledCommands: [CONTEXTUAL_HELP_COMMAND] } } : {}),
    };
  });
}
