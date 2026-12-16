\version "2.24.0"

% A slur, a hairpin and a tie each deliberately forced to break across a system boundary by an
% explicit \break placed inside their span — the exact shape the probe's probe measures to
% determine how a broken spanner's after-line-breaking callback fires (once per piece, per
% docs/GROBLENS-PROBE.md) and how GrobId.piece is populated. Kept minimal and single-purpose,
% mirroring this corpus's other override-behaviour fixtures.
{
  c'4( d' e' f'\< \break g'2 a'\!) c'1~ \break c'1
}
