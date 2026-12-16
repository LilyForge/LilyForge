;; SPDX-License-Identifier: MIT OR Apache-2.0
;;
;; Reference `lsp-mode` configuration for `lilyls-server` (https://github.com/emacs-lsp/lsp-mode,
;; install via `M-x package-install RET lsp-mode RET` or your package manager of choice). This is
;; an alternative to `eglot-config.el` in this same directory -- the two lilypond-mode stubs are
;; declared with `(unless (fboundp ...))` guards so they coexist safely if both files happen to be
;; loaded (e.g. while comparing the two clients), but a real setup only needs one LSP client.

(unless (fboundp 'lilypond-mode)
  (define-derived-mode lilypond-mode prog-mode "LilyPond"
    "A minimal major mode for LilyPond (`.ly`/`.ily`) files, for `lsp-mode` association."
    (setq-local comment-start "%"))
  (add-to-list 'auto-mode-alist '("\\.ly\\'" . lilypond-mode))
  (add-to-list 'auto-mode-alist '("\\.ily\\'" . lilypond-mode)))

;; `lsp-mode` has no bundled client for `lilyls-server`; register one. `lsp-language-id-configuration`
;; maps the major mode to the language id `lilyls-server` reports back in diagnostics/logging.
(with-eval-after-load 'lsp-mode
  (add-to-list 'lsp-language-id-configuration '(lilypond-mode . "lilypond"))
  (lsp-register-client
   (make-lsp-client
    :new-connection (lsp-stdio-connection
                      (list "lilyls-server" "--log-file" "/tmp/lilyls-server.log"))
    :major-modes '(lilypond-mode)
    :server-id 'lilyls
    :priority 1)))

;; `lsp-mode` prompts interactively to pick a project root unless a root-detection strategy is
;; set; `lsp-auto-guess-root` picks the nearest VCS/project root without asking.
(setq lsp-auto-guess-root t)

;; Start automatically when opening a LilyPond file:
(add-hook 'lilypond-mode-hook 'lsp)
