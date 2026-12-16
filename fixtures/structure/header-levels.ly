\version "2.24.0"
% \header at three levels: file, book and score. The innermost wins for that score.
\header { title = "File level" composer = "Anon." }
\book {
  \header { title = "Book level" }
  \score {
    { c4 d }
    \header { piece = "Score level" }
  }
}
