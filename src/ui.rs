//! The package's pages and components for the application's frontend. They come with the crate, so `cargo update`
//! brings the pages that belong to the handlers; `laravel monitor:ui` writes them into the application, where
//! Vite builds them with its own pages.
//!
//! The pages are built from the application's shadcn/ui components, which shadcn puts at `@/components/ui/<name>` in
//! every application, so they look like the rest of it. The command checks they are there before it writes anything.

use std::path::Path;

use laravel::config::Section;
use laravel::config::app::App;
use laravel::console::{Console, command};
use laravel_rust_support::Pages;
use serde::Serialize;

/// What the pages show after a change, as `flash.toast`: `message` is a key of the package's wording.
#[derive(Debug, Serialize)]
pub(crate) struct Toast {
    pub(crate) r#type: &'static str,
    pub(crate) message: &'static str,
}

/// Every file the package writes, by its path under `resources/js`, the same in this repository and in the
/// application. A test checks the list against the folders.
const PAGES: Pages = laravel_rust_support::pages![
    "pages/vendor/monitor/Heartbeats.tsx",
    "pages/vendor/monitor/Issue.tsx",
    "pages/vendor/monitor/Issues.tsx",
    "pages/vendor/monitor/Jobs.tsx",
    "pages/vendor/monitor/Overview.tsx",
    "pages/vendor/monitor/Queries.tsx",
    "pages/vendor/monitor/Routes.tsx",
    "vendor/monitor/components/HourChart.tsx",
    "vendor/monitor/components/IssueTable.tsx",
    "vendor/monitor/components/Path.tsx",
    "vendor/monitor/components/TimingTable.tsx",
    "vendor/monitor/format.ts",
    "vendor/monitor/frame.tsx",
    "vendor/monitor/i18n.ts",
    "vendor/monitor/toasts.ts",
    "vendor/monitor/types.ts",
    "vendor/monitor/ui.tsx",
];

/// Write the package's pages into `resources/js`, replacing what an earlier version wrote there.
///
/// Writes nothing while a shadcn/ui component the pages use is missing, or while a file of the application's own or
/// a symbolic link is where a page goes, and says what to do.
#[command("monitor:ui")]
pub async fn write(app: Section<App>, console: &mut Console) -> laravel::Result<u8> {
    match PAGES.write(&app.resource_path("js")) {
        Ok(written) => {
            console.success(written.to_string());
            Ok(0)
        }
        Err(refusal) => {
            console.error(refusal.to_string());
            Ok(1)
        }
    }
}

/// Fails the test when the application's copy of the pages, in `resources_js`, isn't the one of this version.
///
/// Call it in a test of the application, so `cargo update` turns the suite red until `laravel monitor:ui` ran.
///
/// ```ignore
/// #[test]
/// fn the_pages_of_the_packages_are_current() {
///     laravel_rust_monitor::assert_ui_current("resources/js");
/// }
/// ```
///
/// # Panics
///
/// When a file is missing, differs, or doesn't belong to the package.
pub fn assert_ui_current(resources_js: impl AsRef<Path>) {
    PAGES.assert_current(resources_js.as_ref());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_names_every_file_of_the_package_folders() -> std::io::Result<()> {
        let unlisted = PAGES.unlisted(&Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/js"))?;

        assert!(unlisted.is_empty(), "not in PAGES: {unlisted:?}");
        Ok(())
    }

    #[test]
    fn the_pages_need_the_shadcn_components_they_import() {
        assert_eq!(
            PAGES.shadcn_components().into_iter().collect::<Vec<_>>(),
            ["badge", "button"]
        );
    }
}
