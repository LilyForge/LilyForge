\version "2.24.0"

\header {
  title = "{{title}}"
  subtitle = "Violin"
  composer = "{{composer}}"
  tagline = ##f
}

% Resolved through `include.paths = ["lib"]` in this template's `lilyforge.toml`.
\include "violin.ily"

\score {
  \new Staff \violinMusic
  \layout { }
}
