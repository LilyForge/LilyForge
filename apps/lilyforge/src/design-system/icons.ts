// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * "use **one** lightweight, established,
 * tree-shakeable, license-compatible icon source... use it consistently" — `lucide-react`
 * (`docs/DEPENDENCIES.md`). This module is the one place that imports from it: every icon-taking
 * component (`NavRail`, `StatusChip`, the seven glyph-replacement sites this work also touches)
 * takes a plain string id and resolves it here, so `lucide-react` itself is never imported a
 * second time elsewhere — a curated subset, not `import * as icons from 'lucide-react'`, so an
 * unused icon never ships in the production bundle.
 */

import {
  AlertTriangle,
  ArrowLeft,
  ArrowRight,
  BadgeCheck,
  BookOpen,
  Check,
  CircleX,
  Columns2,
  Copy,
  Ellipsis,
  Eye,
  File,
  FileCode,
  FileMusic,
  FileOutput,
  FilePlus,
  FileText,
  Folder,
  FolderOpen,
  FolderPlus,
  GitBranch,
  Hammer,
  HelpCircle,
  Info,
  Keyboard,
  Lightbulb,
  ListTree,
  Minus,
  Palette,
  RotateCcw,
  SlidersHorizontal,
  Volume2,
  MessageCircleQuestion,
  MoveHorizontal,
  PanelLeft,
  Book,
  Link,
  Link2Off,
  Music,
  PenLine,
  Pause,
  Pencil,
  Play,
  Repeat,
  Square,
  SquareDashed,
  Variable,
  Rows2,
  Search,
  SearchCode,
  TableOfContents,
  SquareMinus,
  SquarePlus,
  Terminal,
  TerminalSquare,
  TextCursorInput,
  X,
  ChevronDown,
  ChevronRight,
  ChevronLeft,
  Layers,
  Maximize,
  Pin,
  ZoomIn,
  SquaresIntersect,
  Tags,
  type LucideIcon,
  Download,
} from 'lucide-react';

export const ICONS = {
  // The preview toolbar.
  'chevron-left': ChevronLeft,
  layers: Layers,
  maximize: Maximize,
  pin: Pin,
  'zoom-in': ZoomIn,
  // Their own glyphs: two rail entries drawn alike can only be told apart by hovering.
  intersect: SquaresIntersect,
  tags: Tags,
  // Workbench navigation (`shell/workbench/registry.ts`'s `WorkbenchPanelDescriptor.icon`).
  'panel-left': PanelLeft,
  'file-code': FileCode,
  eye: Eye,
  terminal: Terminal,
  hammer: Hammer,
  'search-code': SearchCode,
  'alert-triangle': AlertTriangle,
  'move-horizontal': MoveHorizontal,
  'terminal-square': TerminalSquare,
  'message-circle-question': MessageCircleQuestion,
  'list-tree': ListTree,
  search: Search,
  'entry-point': Play,

  // `EvidencePresentation` tones (`StatusChip`'s default icon per tone).
  observed: Eye,
  inferred: Lightbulb,
  unresolved: HelpCircle,
  proposed: PenLine,
  verified: BadgeCheck,
  warning: AlertTriangle,
  error: CircleX,

  // Chrome glyph replacements (close buttons, disclosure carets, checkmarks). `check` is the
  // `Checkbox` primitive's own mark: a drawn glyph from this same set, not the platform's native
  // checkbox rendering, which is the one control a webview cannot restyle and therefore the one
  // control that made every form in this app look like a form on a web page.
  close: X,
  check: Check,
  // The third checkbox state: neither a tick nor empty. A dash, because that is what every
  // platform's own tri-state checkbox draws and the one shape a reader already reads as "some,
  // not all".
  indeterminate: Minus,
  'chevron-down': ChevronDown,
  'chevron-right': ChevronRight,

  // Editor split controls (`editor/tabs/SplitPane.tsx`). These were the last three literal Unicode
  // glyphs in the app's chrome ('⬍', '⊞', '⊟') — rendered by whatever font the platform happened to
  // have, at whatever weight and baseline that font chose, beside `lucide` icons that agree on all
  // three.
  'split-columns': Columns2,
  'split-rows': Rows2,
  'split-add': SquarePlus,
  'split-remove': SquareMinus,

  // Project Explorer row and toolbar glyphs. A file tree without per-row icons is a column of
  // indented words: the eye has to read each label to find out what kind of thing it is, which is
  // the one job an icon does better than text at 13px. `explorer/tree/fileIcon.ts` maps a
  // `ProjectFileDto` onto this set.
  folder: Folder,
  'folder-open': FolderOpen,
  file: File,
  'file-music': FileMusic,
  'file-text': FileText,
  'file-output': FileOutput,
  'new-file': FilePlus,
  'new-folder': FolderPlus,
  'more-actions': Ellipsis,
  pencil: Pencil,
  branch: GitBranch,
  info: Info,
  download: Download,

  // Outline and include-tree glyphs (`navigation/`). One per kind of thing the
  // outline names, for the same reason the file tree has them: a column of indented words makes
  // the reader parse every label to learn what kind of row it is.
  variable: Variable,
  book: Book,
  // The manuals, distinct from the
  // catalogue's closed `book` so the two panels are not the same glyph in the nav rail.
  'book-open': BookOpen,
  'arrow-left': ArrowLeft,
  'arrow-right': ArrowRight,
  copy: Copy,
  'insert-at-cursor': TextCursorInput,
  contents: TableOfContents,
  score: Music,
  block: SquareDashed,
  include: Link,
  'include-unresolved': Link2Off,
  'include-cycle': Repeat,

  // The proofreading transport (`playback/TransportDeck.tsx`, the authoring tools). The three
  // shapes every media transport draws, so a reader never has to read a label to find "play".
  play: Play,
  pause: Pause,
  stop: Square,

  // Settings categories (`settings/registry.ts`) and the per-setting reset.
  appearance: Palette,
  keyboard: Keyboard,
  advanced: SlidersHorizontal,
  sound: Volume2,
  reset: RotateCcw,
} as const satisfies Record<string, LucideIcon>;

export type IconName = keyof typeof ICONS;
