% SPDX-License-Identifier: MIT OR Apache-2.0
% First slur: an explicit thickness override. Second slur: the default, protected comparison.
tourMusic = \relative c' {
  \clef treble
  \key c \major
  \time 4/4
  \slurUp
  \override Slur.thickness = #2
  c4( d e g) |
  \revert Slur.thickness
  a4( g e c) \bar "|."
}
