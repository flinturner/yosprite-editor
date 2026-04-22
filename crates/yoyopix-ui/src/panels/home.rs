use std::path::PathBuf;
use egui::{self, Color32, RichText};
use crate::auth::{AuthState, AuthView, Tier};
use crate::icons::{IconCache, IconId, icon_button};

/// Actions that can be triggered from the home screen.
pub enum HomeAction {
    CreateNew,
    OpenFile,
    OpenRecent(PathBuf),
    RecoverSession,
    OpenRecentIdb(u32),
    // Auth actions
    DoSignUp { email: String, password: String, marketing_opt_in: bool },
    DoLogIn { email: String, password: String },
    DoRedeem { code: String },
    DoLogOut,
    DoUpgrade,
    DoForgotPassword { email: String },
    DoGoogleLogin,
    // Mood board
    OpenMoodBoardNewTab,
}

/// Tracks recently opened file paths (in-memory, non-WASM).
pub struct RecentFiles {
    paths: Vec<PathBuf>,
    max_entries: usize,
}

impl RecentFiles {
    pub fn new() -> Self {
        Self {
            paths: Vec::new(),
            max_entries: 10,
        }
    }

    pub fn add(&mut self, path: PathBuf) {
        // Remove if already in list
        self.paths.retain(|p| p != &path);
        // Insert at front
        self.paths.insert(0, path);
        // Trim to max
        self.paths.truncate(self.max_entries);
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
}

/// Persistent recent files state (WASM, backed by IndexedDB).
pub struct RecentFilesState {
    pub entries: Vec<RecentFileMeta>,
    pub expanded: bool,
    pub loaded: bool,
}

impl RecentFilesState {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            expanded: false,
            loaded: false,
        }
    }
}

/// Lightweight metadata for a recent file entry.
#[derive(Clone)]
pub struct RecentFileMeta {
    pub id: u32,
    pub name: String,
    pub timestamp_ms: f64,
    pub size_bytes: u32,
}

/// Render the compact home screen panel (top half of Home tab).
/// Returns an optional action.
pub fn home_panel(
    ui: &mut egui::Ui,
    icon_cache: &mut IconCache,
    ctx: &egui::Context,
    recent_files: &RecentFiles,
    recent_files_state: &mut RecentFilesState,
    auth: &mut AuthState,
    session_available: bool,
) -> Option<HomeAction> {
    let mut action = None;

    // Show status message toast (auto-dismiss)
    if let Some(msg) = auth.status_message.take() {
        egui::TopBottomPanel::top("home_status_toast").show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&msg).size(13.0).color(Color32::from_rgb(76, 175, 80)));
                if ui.small_button("\u{2715}").clicked() {
                    // dismissed
                }
            });
        });
    }

    let logged_in = !auth.requires_login();

    // ── Two-column layout: Left (files/actions) | Right (auth/news) ──
    ui.columns(2, |columns| {
        // ── LEFT COLUMN: Files & Actions ──
        left_column(
            &mut columns[0],
            icon_cache,
            ctx,
            recent_files,
            recent_files_state,
            &mut action,
            logged_in,
            session_available,
        );

        // ── RIGHT COLUMN: Auth & News ──
        right_column(&mut columns[1], auth, &mut action);
    });

    action
}

// ────────────────────────────── Left Column ──────────────────────────────

fn left_column(
    ui: &mut egui::Ui,
    icon_cache: &mut IconCache,
    ctx: &egui::Context,
    #[allow(unused_variables)]
    recent_files: &RecentFiles,
    #[allow(unused_variables)]
    recent_files_state: &mut RecentFilesState,
    action: &mut Option<HomeAction>,
    logged_in: bool,
    session_available: bool,
) {
    ui.add_space(20.0);

    // Heading (compact)
    ui.vertical_centered(|ui| {
        ui.heading(RichText::new("YoSprite").size(32.0).strong());
        ui.add_space(2.0);
        ui.label(RichText::new("Pixel Art Editor").size(14.0).weak());
    });
    ui.add_space(16.0);

    // Action buttons (centered) — disabled until user signs in
    ui.horizontal(|ui| {
        let available = ui.available_width();
        let button_width = 130.0;
        let spacing = 12.0;
        let total_width = button_width * 2.0 + spacing;
        let left_pad = ((available - total_width) / 2.0).max(0.0);
        ui.add_space(left_pad);

        ui.add_enabled_ui(logged_in, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(button_width);
                    let resp = icon_button(ui, icon_cache, ctx, IconId::CreateNew, "Create New Sprite", 28.0);
                    if resp.clicked() {
                        *action = Some(HomeAction::CreateNew);
                    }
                    if !logged_in {
                        resp.on_disabled_hover_text("Sign up to create sprites");
                    }
                });

                ui.add_space(spacing);

                ui.vertical(|ui| {
                    ui.set_width(button_width);
                    let resp = icon_button(ui, icon_cache, ctx, IconId::OpenFile, "Open File", 28.0);
                    if resp.clicked() {
                        *action = Some(HomeAction::OpenFile);
                    }
                    if !logged_in {
                        resp.on_disabled_hover_text("Sign up to open files");
                    }
                });
            });
        });
    });

    // Recover Last Session button
    if session_available && logged_in {
        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            let resp = icon_button(
                ui,
                icon_cache,
                ctx,
                IconId::RecoverFiles,
                "Recover Last Session",
                28.0,
            );
            if resp.clicked() {
                *action = Some(HomeAction::RecoverSession);
            }
        });
    }

    // PWA install / update buttons (WASM only)
    #[cfg(target_arch = "wasm32")]
    {
        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            if crate::pwa::has_install_prompt() {
                if ui.button("\u{1f4e5} Install App").clicked() {
                    crate::pwa::trigger_install();
                }
                ui.add_space(4.0);
            }
            if crate::pwa::has_update_available() {
                ui.label(
                    RichText::new("A new version is available!")
                        .size(12.0)
                        .color(Color32::from_rgb(76, 175, 80)),
                );
                if ui.small_button("Reload to update").clicked() {
                    crate::pwa::apply_update();
                }
            }
        });
    }

    ui.add_space(12.0);

    // Recent files — WASM version (IndexedDB-backed)
    #[cfg(target_arch = "wasm32")]
    {
        if recent_files_state.loaded && !recent_files_state.entries.is_empty() {
            ui.separator();
            ui.add_space(4.0);
            ui.label(RichText::new("Recent Files").size(14.0).strong());
            ui.add_space(4.0);

            let visible_count = 5;
            let total = recent_files_state.entries.len();
            let show_count = if recent_files_state.expanded {
                total
            } else {
                total.min(visible_count)
            };

            for entry in &recent_files_state.entries[..show_count] {
                ui.horizontal(|ui| {
                    let time_str = relative_time(entry.timestamp_ms);
                    if ui
                        .link(&entry.name)
                        .on_hover_text(format!("{} \u{2014} {}", time_str, format_size(entry.size_bytes)))
                        .clicked()
                    {
                        *action = Some(HomeAction::OpenRecentIdb(entry.id));
                    }
                    ui.label(
                        RichText::new(time_str)
                            .size(10.0)
                            .weak(),
                    );
                });
            }

            if total > visible_count {
                ui.add_space(2.0);
                let label = if recent_files_state.expanded {
                    "Less..."
                } else {
                    "More..."
                };
                if ui.small_button(label).clicked() {
                    recent_files_state.expanded = !recent_files_state.expanded;
                }
            }
        }
    }

    // Recent files — non-WASM version (in-memory PathBuf)
    #[cfg(not(target_arch = "wasm32"))]
    {
        if !recent_files.paths().is_empty() {
            ui.separator();
            ui.add_space(4.0);
            ui.label(RichText::new("Recent Files").size(14.0).strong());
            ui.add_space(4.0);

            for path in recent_files.paths() {
                let display = path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("???");
                let full_path = path.to_string_lossy();

                if ui.button(display).on_hover_text(full_path.as_ref()).clicked() {
                    *action = Some(HomeAction::OpenRecent(path.clone()));
                }
            }
        }
    }
}

// ────────────────────────────── Helpers ──────────────────────────────

/// Format a timestamp as a relative time string ("Just now", "3 min ago", etc.)
#[allow(dead_code)]
fn relative_time(timestamp_ms: f64) -> String {
    #[cfg(target_arch = "wasm32")]
    let now = js_sys::Date::now();
    #[cfg(not(target_arch = "wasm32"))]
    let now = 0.0;

    let diff_ms = (now - timestamp_ms).max(0.0);
    let secs = (diff_ms / 1000.0) as u64;
    let mins = secs / 60;
    let hours = mins / 60;
    let days = hours / 24;

    if secs < 60 {
        "Just now".to_string()
    } else if mins < 60 {
        format!("{} min ago", mins)
    } else if hours < 24 {
        format!("{} hr ago", hours)
    } else if days == 1 {
        "Yesterday".to_string()
    } else if days < 30 {
        format!("{} days ago", days)
    } else {
        format!("{} mo ago", days / 30)
    }
}

/// Format file size in human-readable form.
#[allow(dead_code)]
fn format_size(bytes: u32) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

// ────────────────────────────── Right Column ──────────────────────────────

fn right_column(
    ui: &mut egui::Ui,
    auth: &mut AuthState,
    action: &mut Option<HomeAction>,
) {
    ui.add_space(20.0);

    // ── Tier badge ──
    render_tier_badge(ui, auth);
    ui.add_space(12.0);

    // ── Auth section ──
    ui.separator();
    ui.add_space(6.0);
    render_auth_section(ui, auth, action);

    ui.add_space(12.0);

    // ── News section ──
    ui.separator();
    ui.add_space(6.0);
    render_news_section(ui, auth);

    ui.add_space(12.0);

    // ── Open Mood Board in New Tab ──
    ui.separator();
    ui.add_space(6.0);
    if ui.button("\u{2197} Open Mood Board in New Tab").clicked() {
        *action = Some(HomeAction::OpenMoodBoardNewTab);
    }
}

// ────────────────────────────── Tier Badge ──────────────────────────────

fn render_tier_badge(ui: &mut egui::Ui, auth: &AuthState) {
    let tier = auth.current_tier();

    match tier {
        Tier::Tester => {
            ui.horizontal(|ui| {
                ui.label(RichText::new("\u{2b50} Tester").size(16.0).strong().color(Color32::from_rgb(76, 175, 80)));
            });
            ui.add_space(2.0);
            ui.label(RichText::new("Early access \u{2014} does not reflect the final product").size(11.0).weak().italics());
            if let Some(email) = auth.email() {
                ui.add_space(2.0);
                ui.label(RichText::new(email).size(11.0).weak());
            }
        }
        Tier::Free => {
            ui.label(RichText::new("Free Tier").size(16.0).strong());
            ui.add_space(2.0);
            ui.label(RichText::new(auth.export_status_text()).size(12.0).weak());
            if let Some(email) = auth.email() {
                ui.add_space(2.0);
                ui.label(RichText::new(email).size(11.0).weak());
            }
        }
        Tier::Anonymous => {
            ui.label(RichText::new("Welcome to YoSprite").size(16.0).strong());
            ui.add_space(2.0);
            ui.label(RichText::new("Sign up to unlock exporting and more").size(12.0).weak());
        }
    }
}

// ────────────────────────────── Auth Section ──────────────────────────────

fn render_auth_section(
    ui: &mut egui::Ui,
    auth: &mut AuthState,
    action: &mut Option<HomeAction>,
) {
    let view = auth.auth_view.clone();

    match view {
        AuthView::Landing => {
            render_landing(ui, auth, action);
        }
        AuthView::SignUp { .. } => {
            render_signup_form(ui, auth, action);
        }
        AuthView::LogIn { .. } => {
            render_login_form(ui, auth, action);
        }
        AuthView::ForgotPassword { .. } => {
            render_forgot_password_form(ui, auth, action);
        }
        AuthView::RedeemCode { .. } => {
            render_redeem_form(ui, auth, action);
        }
        AuthView::LoggedIn => {
            render_logged_in(ui, auth, action);
        }
    }
}

fn render_landing(
    ui: &mut egui::Ui,
    auth: &mut AuthState,
    action: &mut Option<HomeAction>,
) {
    ui.label(RichText::new("Account").size(14.0).strong());
    ui.add_space(6.0);

    if ui.button("\u{270f} Sign Up (Free)").clicked() {
        auth.auth_view = AuthView::new_signup();
    }
    ui.add_space(4.0);
    if ui.button("\u{1f511} Log In").clicked() {
        auth.auth_view = AuthView::new_login();
    }
    ui.add_space(6.0);
    if ui.button("G  Sign in with Google").clicked() {
        *action = Some(HomeAction::DoGoogleLogin);
    }
    ui.add_space(6.0);
    if ui.small_button("Redeem a code").clicked() {
        auth.auth_view = AuthView::new_redeem();
    }
}

fn render_signup_form(
    ui: &mut egui::Ui,
    auth: &mut AuthState,
    action: &mut Option<HomeAction>,
) {
    ui.label(RichText::new("Create Account").size(14.0).strong());
    ui.add_space(4.0);

    let mut do_cancel = false;

    if let AuthView::SignUp { ref mut email, ref mut password, ref mut confirm, ref error, loading, ref mut marketing_opt_in } = auth.auth_view {
        ui.label("Email:");
        ui.text_edit_singleline(email);
        ui.add_space(4.0);

        ui.label("Password:");
        ui.add(egui::TextEdit::singleline(password).password(true));
        ui.add_space(4.0);

        ui.label("Confirm password:");
        ui.add(egui::TextEdit::singleline(confirm).password(true));
        ui.add_space(4.0);

        ui.checkbox(marketing_opt_in, "Send me updates and offers");
        ui.add_space(4.0);

        if let Some(err) = error {
            ui.label(RichText::new(err).size(12.0).color(Color32::from_rgb(244, 67, 54)));
            ui.add_space(4.0);
        }

        let can_submit = !email.is_empty() && !password.is_empty() && password == confirm && !loading;
        if ui.add_enabled(can_submit, egui::Button::new("Create Account")).clicked() {
            *action = Some(HomeAction::DoSignUp {
                email: email.clone(),
                password: password.clone(),
                marketing_opt_in: *marketing_opt_in,
            });
        }
        if ui.small_button("Cancel").clicked() {
            do_cancel = true;
        }

        if !password.is_empty() && !confirm.is_empty() && password != confirm {
            ui.label(RichText::new("Passwords don't match").size(11.0).color(Color32::from_rgb(255, 152, 0)));
        }

        if loading {
            ui.spinner();
        }
    }

    if do_cancel {
        auth.auth_view = AuthView::Landing;
    }
}

fn render_login_form(
    ui: &mut egui::Ui,
    auth: &mut AuthState,
    action: &mut Option<HomeAction>,
) {
    ui.label(RichText::new("Log In").size(14.0).strong());
    ui.add_space(4.0);

    let mut do_cancel = false;
    let mut do_forgot = false;

    if let AuthView::LogIn { ref mut email, ref mut password, ref error, loading } = auth.auth_view {
        ui.label("Email:");
        ui.text_edit_singleline(email);
        ui.add_space(4.0);

        ui.label("Password:");
        ui.add(egui::TextEdit::singleline(password).password(true));
        ui.add_space(2.0);

        if ui.small_button("Forgot password?").clicked() {
            do_forgot = true;
        }
        ui.add_space(4.0);

        if let Some(err) = error {
            ui.label(RichText::new(err).size(12.0).color(Color32::from_rgb(244, 67, 54)));
            ui.add_space(4.0);
        }

        let can_submit = !email.is_empty() && !password.is_empty() && !loading;
        if ui.add_enabled(can_submit, egui::Button::new("Log In")).clicked() {
            *action = Some(HomeAction::DoLogIn {
                email: email.clone(),
                password: password.clone(),
            });
        }

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(4.0);
        if ui.button("G  Sign in with Google").clicked() {
            *action = Some(HomeAction::DoGoogleLogin);
        }

        ui.add_space(4.0);
        if ui.small_button("Cancel").clicked() {
            do_cancel = true;
        }

        if loading {
            ui.spinner();
        }
    }

    if do_forgot {
        auth.auth_view = AuthView::new_forgot_password();
    } else if do_cancel {
        auth.auth_view = AuthView::Landing;
    }
}

fn render_forgot_password_form(
    ui: &mut egui::Ui,
    auth: &mut AuthState,
    action: &mut Option<HomeAction>,
) {
    ui.label(RichText::new("Reset Password").size(14.0).strong());
    ui.add_space(4.0);

    let mut do_cancel = false;

    if let AuthView::ForgotPassword { ref mut email, ref error, loading, sent } = auth.auth_view {
        if sent {
            ui.label(
                RichText::new("If an account exists with that email, we sent a reset link. Check your inbox.")
                    .size(12.0)
                    .color(Color32::from_rgb(76, 175, 80)),
            );
            ui.add_space(8.0);
            if ui.small_button("Back to Login").clicked() {
                do_cancel = true;
            }
        } else {
            ui.label(RichText::new("Enter your email and we'll send a reset link.").size(12.0).weak());
            ui.add_space(4.0);

            ui.label("Email:");
            ui.text_edit_singleline(email);
            ui.add_space(4.0);

            if let Some(err) = error {
                ui.label(RichText::new(err).size(12.0).color(Color32::from_rgb(244, 67, 54)));
                ui.add_space(4.0);
            }

            let can_submit = !email.is_empty() && !loading;
            if ui.add_enabled(can_submit, egui::Button::new("Send Reset Link")).clicked() {
                *action = Some(HomeAction::DoForgotPassword { email: email.clone() });
            }
            if ui.small_button("Cancel").clicked() {
                do_cancel = true;
            }

            if loading {
                ui.spinner();
            }
        }
    }

    if do_cancel {
        auth.auth_view = AuthView::new_login();
    }
}

fn render_redeem_form(
    ui: &mut egui::Ui,
    auth: &mut AuthState,
    action: &mut Option<HomeAction>,
) {
    ui.label(RichText::new("Redeem Code").size(14.0).strong());
    ui.add_space(2.0);
    ui.label(RichText::new("Enter a promo or Patreon code").size(11.0).weak());
    ui.add_space(4.0);

    let mut do_cancel = false;

    if let AuthView::RedeemCode { ref mut code, ref error, loading } = auth.auth_view {
        ui.label("Code:");
        ui.text_edit_singleline(code);
        ui.add_space(4.0);

        if let Some(err) = error {
            ui.label(RichText::new(err).size(12.0).color(Color32::from_rgb(244, 67, 54)));
            ui.add_space(4.0);
        }

        let can_submit = !code.is_empty() && !loading;
        if ui.add_enabled(can_submit, egui::Button::new("Redeem")).clicked() {
            *action = Some(HomeAction::DoRedeem { code: code.clone() });
        }
        if ui.small_button("Cancel").clicked() {
            do_cancel = true;
        }

        if loading {
            ui.spinner();
        }
    }

    if do_cancel {
        if auth.session.is_some() {
            auth.auth_view = AuthView::LoggedIn;
        } else {
            auth.auth_view = AuthView::Landing;
        }
    }
}

fn render_logged_in(
    ui: &mut egui::Ui,
    auth: &mut AuthState,
    action: &mut Option<HomeAction>,
) {
    let tier = auth.current_tier();

    // Upgrade prompt for Free users
    if tier == Tier::Free {
        ui.add_space(4.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(RichText::new("Unlock Full Access").size(13.0).strong());
            ui.add_space(2.0);
            ui.label(RichText::new("Get all tools, unlimited exports, and\nthe Animator \u{2014} one-time purchase.").size(11.0));
            ui.add_space(4.0);
            if ui.button("\u{2b50} Buy YoSprite (\u{00a3}11)").clicked() {
                *action = Some(HomeAction::DoUpgrade);
            }
        });
        ui.add_space(6.0);

        if ui.small_button("Redeem a code").clicked() {
            auth.auth_view = AuthView::new_redeem();
        }
        ui.add_space(4.0);
    }

    // Auth method indicator
    if let Some(session) = &auth.session {
        ui.label(
            RichText::new(session.auth_provider.label())
                .size(11.0)
                .weak()
                .italics(),
        );

        // "Set a password" link for Google-only users
        if session.auth_provider == crate::auth::AuthProvider::Google {
            if ui.small_button("Set a password").clicked() {
                auth.auth_view = AuthView::new_forgot_password();
            }
        }
        ui.add_space(4.0);
    }

    // Log out
    if ui.small_button("Log Out").clicked() {
        *action = Some(HomeAction::DoLogOut);
    }
}

// ────────────────────────────── News Section ──────────────────────────────

fn render_news_section(ui: &mut egui::Ui, auth: &AuthState) {
    ui.label(RichText::new("News & Updates").size(14.0).strong());
    ui.add_space(4.0);

    if auth.news_items.is_empty() {
        ui.label(RichText::new("No news yet").size(12.0).weak());
    } else {
        for item in &auth.news_items {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&item.title).size(12.0).strong());
                ui.label(RichText::new(&item.date).size(10.0).weak());
            });
            ui.label(RichText::new(&item.body).size(11.0).weak());
            ui.add_space(4.0);
        }
    }
}
