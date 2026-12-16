\version "2.24.0"

% A score whose prefatory matter — the staff symbol, the automatically inserted clef and the
% closing bar line — is entirely LilyPond-synthesised with no direct musical cause. The probe's
% probe uses this to confirm its GrobId scheme still produces something stable for such a grob,
% using context_path and ordinal alone where moment is degenerate (docs/ARCHITECTURE.md §6.3).
{
  c'4 d' e' f'
}
