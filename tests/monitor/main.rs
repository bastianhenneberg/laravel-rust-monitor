//! The monitor as an application uses it: its pages, its reports, its snapshot and its commands.

mod commands;
mod common;
mod health;
mod heartbeats;
mod issues;
#[cfg(feature = "mcp")]
mod mcp;
#[cfg(feature = "ui")]
mod pages;
mod reports;
