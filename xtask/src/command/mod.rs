// SPDX-License-Identifier: MIT OR Apache-2.0

//! One module per subcommand.
//!
//! Each exposes an `Args` type deriving [`clap::Args`] and a
//! `run(&Context, Args) -> anyhow::Result<()>`. A new subcommand is a new module here plus a
//! variant in `crate::Command`; nothing else in `xtask` needs to change.

pub(crate) mod capture_logs;
pub(crate) mod check_layers;
pub(crate) mod check_ls_handlers;
pub(crate) mod ci;
pub(crate) mod docs;
pub(crate) mod fmt;
pub(crate) mod gen_builtins;
pub(crate) mod gen_probe;
pub(crate) mod gen_schema;
pub(crate) mod gen_ts;
pub(crate) mod measure_conformance;
pub(crate) mod perf;
pub(crate) mod release;
pub(crate) mod release_build;
pub(crate) mod release_manifest;
pub(crate) mod release_notices;
pub(crate) mod reliability;
