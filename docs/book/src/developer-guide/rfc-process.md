# The RFC process

**The RFC process does not exist yet.** When it is established it creates `docs/rfc/`, with a
template, the lifecycle of a proposal, its relationship to the
[ADRs](https://github.com/LilyForge/LilyForge/tree/main/docs/adr), and the rules for fitting new work
into the development plan.

Until then, an architectural change is made by writing an ADR. The existing ones under
[`docs/adr/`](https://github.com/LilyForge/LilyForge/tree/main/docs/adr) are the model: the decision, the
alternatives that were genuinely considered, and the costs accepted — not a justification written
after the fact.

Changes that require an ADR, per
[`docs/CONVENTIONS.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/CONVENTIONS.md):

- relaxing `#![deny(missing_docs)]` or `#![forbid(unsafe_code)]` in any crate;
- any breaking change to a published API;
- introducing a git dependency, which `deny.toml` refuses by default;
- changing the layer rules in `layers.toml`, together with `docs/ARCHITECTURE.md`.
