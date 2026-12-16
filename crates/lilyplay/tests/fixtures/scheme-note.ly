% SPDX-License-Identifier: MIT OR Apache-2.0
%
% Original material: a note built by Scheme, whose origin is the Scheme expression.

\version "2.24.0"

\score {
  \new Staff = "s" {
    c'4 #(make-music 'NoteEvent 'duration (ly:make-duration 2) 'pitch (ly:make-pitch 0 1)) e'2
  }
  \midi { }
}
