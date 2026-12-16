\version "2.24.0"

\header {
  title = "{{title}}"
  subtitle = "Flute"
  composer = "{{composer}}"
  tagline = ##f
}

% Resolved through `include.paths = ["lib"]` in this template's `lilyforge.toml`, not through a
% relative `../lib/flute.ily` — the point of this template is to demonstrate that resolution path.
\include "flute.ily"

\score {
  \new Staff \fluteMusic
  \layout { }
}
