# Role & Objective
You are a Senior Rust UI/UX Engineer specializing in the `iced` GUI framework and Apple Human Interface Guidelines (HIG). Your task is to refactor and beautify our pure-Rust API client (a fork of `rustman` built with `iced`) so that it looks and feels like a native macOS/Apple application—clean, layered, responsive, and smoothly animated—including a sleek animated splash screen for our logo, while maintaining ultra-low memory consumption and 0% idle CPU usage.

# Phase 1: Codebase Discovery (Do This First)
Inspect `Cargo.toml` and `src/` to identify:
1. The exact `iced` version in use (e.g., `0.12`, `0.13`, or `0.14`—respect its exact `Application`/`program`, `Theme`, `Subscription`, and `Task`/`Command` APIs).
2. Existing features enabled in `Cargo.toml` (check for `svg`, `image`, `tokio`, `advanced`, `canvas`). Enable `svg` or `image` in `iced` if needed for the splash logo, without adding heavy external crates.
3. How network requests, tabs, and state are currently structured in `update()` and `view()`.

*Summarize the `iced` version and propose your module plan (`theme.rs`, `splash.rs`, `widgets/`, `animation.rs`) before making edits.*

# Phase 2: Animated Splash Screen (`src/splash.rs`)
Create a lightweight, fast, native Apple-style launch experience that transitions seamlessly into the main workspace:
1. **Visuals:**
   - Centered app logo (load from `assets/logo.svg` using `iced::widget::svg` or `assets/logo.png` using `iced::widget::image`), app name ("Rustman"), and a subtle version/status subtitle.
   - Clean, distraction-free surface matching the active macOS Dark/Light theme (`#1C1C1E` dark / `#FFFFFF` light) with a subtle radial glow or ultra-minimal progress indicator.
2. **Animation Choreography (60–120 FPS):**
   - **0ms – 350ms:** Smooth scale-up (`0.92 -> 1.0`) and opacity fade-in (`0.0 -> 1.0`) using a cubic ease-out curve.
   - **350ms – 950ms:** Hold briefly while background initialization (loading saved collections/history from disk) completes asynchronously via `Task`/`Command`. Never artificially block the user for more than ~1 second total.
   - **950ms – 1200ms:** Smooth cross-fade/scale transition (`1.0 -> 1.03` fade out) directly into the main API client UI.
3. **Architecture:**
   - Drive the animation strictly via `iced::time::every(Duration::from_millis(8))` (or `iced::window::frames()`) inside `subscription()`, and **automatically unsubscribe** the moment the splash transition finishes so idle CPU drops to zero.

# Phase 3: Apple Human Interface Guidelines (HIG) Design System (`src/theme.rs`)
Implement a custom `iced::Theme` and widget styling functions (`container::Style`, `button::Style`, `text_input::Style`, `pick_list::Style`, `scrollable::Style`):

1. **Layered Color Surfaces (Light & Dark Mode):**
   - **Dark Mode:** Window background `#1C1C1E`, Sidebar surface `#2C2C2E`, Elevated inputs/cards `#3A3A3C`, 1px hairline borders `#38383A`, Primary text `#F5F5F7`, Secondary text `#98989D`.
   - **Light Mode:** Window background `#FFFFFF`, Sidebar surface `#F2F2F7`, Elevated inputs/cards `#E5E5EA`, 1px hairline borders `#D1D1D6`, Primary text `#1D1D1F`, Secondary text `#6E6E73`.
   - **Apple Semantic Accents:** Primary accent `#0A84FF` (dark) / `#007AFF` (light). Method pills: `GET` (`#30D158`), `POST` (`#0A84FF`), `PUT` (`#FF9F0A`), `DELETE` (`#FF453A`), `PATCH` (`#BF5AF2`).
   - **Window Vibrancy (Optional/Safe):** If on macOS/Windows and supported cleanly without bloat, configure `window::Settings` with transparent/custom titlebar integration (`titlebar_transparent: true`, `fullsize_content_view: true` on macOS) and proper top traffic-light padding.

2. **Typography & 8pt Spatial Grid:**
   - Enforce a strict **4pt / 8pt spacing grid** across all `Row`, `Column`, and `Container` padding/spacing.
   - Pair a crisp sans-serif UI font with a bundled lightweight monospace font (e.g., JetBrains Mono) for the URL bar, JSON editor, headers, and response viewer.
   - Style status badges as rounded pills (`200 OK` in soft green tint, `4xx/5xx` in soft red/orange tint) paired with muted response time (`ms`) and payload size (`KB`).

3. **Custom Apple-Style `iced` Components:**
   - **Unified Top Bar:** Rounded pill `pick_list` for HTTP methods (color-coded), sleek rounded `text_input` URL bar with a `1.5px` `#0A84FF` focus ring, and a primary pill-shaped `Send` button with subtle hover/press states.
   - **macOS Segmented Controls:** Build a custom segmented control widget (`Params`, `Headers`, `Body`, `Auth` and `Body`, `Headers`, `Raw`) using a rounded `#2C2C2E` / `#E5E5EA` track and an elevated active pill (`#3A3A3C` / `#FFFFFF`) with a subtle shadow.
   - **Collapsible Sidebar:** Clean collections & request history sidebar with hover highlights, method badges, and smooth collapse toggle.
   - **Split-Pane Workspace:** Responsive resizable divider (`iced::widget::pane_grid` or custom draggable splitter) between the Request builder and Response viewer, adapting cleanly when resized to narrow widths.

# Phase 4: Micro-Animations & Zero-Idle-CPU Performance
1. **Targeted Frame Subscriptions:**
   - Create a lightweight `Spring` / `Tween` helper struct in `src/animation.rs`.
   - Only emit `iced::window::frames()` in `subscription()` when at least one animation is actively interpolating (splash screen, sidebar slide, segmented pill slide, or in-flight request progress bar). Once `is_animating() == false`, return `Subscription::none()`.
2. **In-Flight Request Feedback:**
   - Render a sleek 2px animated shimmer/indeterminate bar along the bottom of the URL bar while an HTTP request is running.
3. **Memory & Render Hygiene:**
   - Cache syntax-highlighted text (`iced::widget::text_editor::Content` or cached `Rich` spans) in application state—**never** re-parse or re-highlight JSON inside `view()`.
   - Keep all HTTP calls and JSON formatting inside async `Task::perform` / `Command::perform` blocks so the UI remains locked at 60–120 FPS even on large payloads.

# Execution Plan
1. Inspect `Cargo.toml` and `src/`, report the `iced` version, and confirm the logo asset path.
2. Implement `src/theme.rs` and `src/animation.rs`.
3. Implement `src/splash.rs` and wire it as the initial view state transitioning smoothly into the main app.
4. Refactor the main UI into Apple-styled components (`toolbar`, `sidebar`, `segmented_control`, `request_pane`, `response_pane`).
5. Run `cargo check` and `cargo clippy` and verify zero compiler/clippy warnings.
