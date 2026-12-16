//! The usage details window: filters, tiles, the daily cost chart by account, the
//! by-model / by-account / by-project tables, the weekday x hour heatmap and the token
//! split, for one product. The numbers come from `details::build`; this file only draws.

use chrono::{Local, NaiveDate, TimeZone, Timelike};
use gpui::{
    Context, Div, Entity, FontWeight, Hsla, IntoElement, MouseButton, ParentElement, Render,
    SharedString, Styled, Subscription, Window, deferred, div, prelude::*, px, relative, rgb,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::SystemTime;

use crate::attribution::Owner;
use crate::details::{self, Details, Filter, Range, day_label};

// The daily chart and the heatmap.
#[path = "details_charts.rs"]
mod charts;
use crate::i18n::l;
use crate::lf;
use crate::pricing::PriceBook;
use crate::quota_history;
use crate::settings_ui::UI_FONT;
use crate::ui::{group, token_split};
use crate::usage::{Rec, format_tokens, format_usd, project_name};
use crate::{AppState, Globals, Product};

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// The window's palette; the text and line colours are the popover's.
struct T {
    bg: u32,
    card: u32,
    hairline: u32,
    /// Lines between table rows.
    row: u32,
    /// The chart's gridlines.
    grid: u32,
    track: u32,
    raised: u32,
    hover: u32,
    text: u32,
    secondary: u32,
    tertiary: u32,
    tip_bg: u32,
    tip_text: u32,
    tip_secondary: u32,
    series: [u32; 8],
}

const LIGHT: T = T {
    bg: 0xfafaf9,
    card: 0xffffff,
    hairline: 0xe8e7e3,
    row: 0xf1f1ef,
    grid: 0xeeeeec,
    track: 0xe9e8e4,
    raised: 0xffffff,
    hover: 0xf1f0ec,
    text: 0x1d1d1f,
    secondary: 0x6e6e73,
    tertiary: 0xa1a1a6,
    tip_bg: 0x1d1d1f,
    tip_text: 0xffffff,
    tip_secondary: 0xc7c7cc,
    series: [
        0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xec4647,
    ],
};

const DARK: T = T {
    bg: 0x1f1f1e,
    card: 0x272726,
    hairline: 0x353533,
    row: 0x2f2f2d,
    grid: 0x333331,
    track: 0x363634,
    raised: 0x4a4a47,
    hover: 0x333331,
    text: 0xf2f2f0,
    secondary: 0xa1a1a6,
    tertiary: 0x707074,
    tip_bg: 0x3d3d3a,
    tip_text: 0xf2f2f0,
    tip_secondary: 0xb4b4b8,
    series: [
        0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0xeb6263,
    ],
};

/// The "other" accounts' colour, in both themes.
const OTHER: u32 = 0x9a9a98;

fn t() -> &'static T {
    if crate::theme::is_dark() {
        &DARK
    } else {
        &LIGHT
    }
}

/// Space between the cards.
const GAP: f32 = 10.0;
/// Table column widths.
const COST_W: f32 = 76.0;
const NUM_W: f32 = 58.0;
const SHARE_W: f32 = 72.0;
const RAN_OUT_W: f32 = 74.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Menu {
    Account,
    Project,
}

#[derive(Clone)]
enum Pick {
    Account(Option<Owner>),
    Project(Option<Arc<str>>),
}

/// What a view is built from. `details::build` runs again only when one of these
/// changes, not on every notify of the app state (an account reload, a hover).
#[derive(Clone)]
struct Inputs {
    product: Product,
    records: Arc<Vec<Rec>>,
    prices: Arc<PriceBook>,
    /// The product's accounts in slot / list order, which sets the colours.
    order: Vec<Owner>,
    range: Range,
    account: Option<Owner>,
    project: Option<Arc<str>>,
    day: NaiveDate,
}

/// Whether a view built from `old` is stale for `new`. The record and price lists are
/// compared by pointer: each scan replaces them with new `Arc`s.
fn needs_rebuild(old: Option<&Inputs>, new: &Inputs) -> bool {
    let Some(old) = old else {
        return true;
    };
    !(old.product == new.product
        && Arc::ptr_eq(&old.records, &new.records)
        && Arc::ptr_eq(&old.prices, &new.prices)
        && old.order == new.order
        && old.range == new.range
        && old.account == new.account
        && old.project == new.project
        && old.day == new.day)
}

/// The cheap part of a view, refreshed on every state notify: names (Codex aliases can
/// change) and the "5h ran out" counts from the cached quota history.
#[derive(Clone, Default)]
struct Labels {
    names: HashMap<Owner, String>,
    /// 5h windows that ran out since the range start, per account shown.
    ran_out: HashMap<Owner, u32>,
    history_since: Option<i64>,
}

/// What one filter setting shows, worked out once per change rather than per frame.
#[derive(Clone)]
struct View {
    inputs: Inputs,
    d: Details,
    labels: Labels,
    start: i64,
    /// The product has no records at all (yet).
    no_records: bool,
}

pub struct DetailsRoot {
    state: Entity<AppState>,
    product: Product,
    filter: Filter,
    menu: Option<Menu>,
    hover_bar: Option<usize>,
    hover_cell: Option<(usize, usize)>,
    view: Option<Rc<View>>,
    /// The app state changed since the labels were worked out.
    labels_stale: bool,
    /// The quota history, read again only when the file's modification time changes.
    history: Vec<quota_history::Sample>,
    history_mtime: Option<SystemTime>,
    _subs: Vec<Subscription>,
}

impl DetailsRoot {
    pub fn new(product: Product, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = cx.global::<Globals>().state.clone();
        let subs = vec![
            cx.observe(&state, |this: &mut Self, _, cx| {
                this.labels_stale = true;
                this.reload_history();
                cx.notify();
            }),
            cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
        ];
        cx.on_release(|_, cx| {
            cx.global_mut::<Globals>().details_window = None;
        })
        .detach();
        let range = match std::env::var("SWAPBAR_DETAILS_RANGE").as_deref() {
            Ok("today") => Range::Today,
            Ok("7") => Range::Days7,
            Ok("90") => Range::Days90,
            _ => Range::Days30,
        };
        DetailsRoot {
            state,
            product,
            filter: Filter {
                range,
                account: None,
                project: None,
            },
            menu: None,
            hover_bar: None,
            hover_cell: None,
            view: None,
            labels_stale: true,
            history: quota_history::load(),
            history_mtime: quota_history::modified(),
            _subs: subs,
        }
    }

    fn reload_history(&mut self) {
        let mtime = quota_history::modified();
        if mtime != self.history_mtime {
            self.history = quota_history::load();
            self.history_mtime = mtime;
        }
    }

    /// Show `product`; its account and project filters start over, since another
    /// product's accounts and projects match nothing.
    pub fn show(&mut self, product: Product, cx: &mut Context<Self>) {
        if product != self.product {
            self.product = product;
            self.filter.account = None;
            self.filter.project = None;
        }
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.hover_bar = None;
        self.hover_cell = None;
        cx.notify();
    }

    fn pick(&mut self, pick: Pick, cx: &mut Context<Self>) {
        match pick {
            Pick::Account(a) => self.filter.account = a,
            Pick::Project(p) => self.filter.project = p,
        }
        self.changed(cx);
    }

    fn inputs(&self, s: &AppState) -> Inputs {
        let (records, order) = match self.product {
            Product::Claude => (
                s.records.clone(),
                s.accounts
                    .iter()
                    .flat_map(|l| &l.accounts)
                    .map(|a| Owner::Account(a.number, a.email.as_str().into()))
                    .collect(),
            ),
            Product::Codex => (
                s.codex_records.clone(),
                s.codex
                    .iter()
                    .flat_map(|l| &l.accounts)
                    .map(|a| Owner::Codex(a.account_id().into()))
                    .collect(),
            ),
        };
        Inputs {
            product: self.product,
            records,
            prices: s.prices.clone(),
            order,
            range: self.filter.range,
            account: self.filter.account.clone(),
            project: self.filter.project.clone(),
            day: Local::now().date_naive(),
        }
    }

    /// The heavy part: one pass over every record of the product.
    fn build_view(&self, inputs: Inputs) -> View {
        let now = Local::now();
        let d = details::build(
            &inputs.records,
            &inputs.prices,
            &self.filter,
            &inputs.order,
            now,
        );
        View {
            start: self.filter.range.start(now),
            no_records: inputs.records.is_empty(),
            labels: Labels::default(),
            inputs,
            d,
        }
    }

    fn labels(&self, s: &AppState, v: &View) -> Labels {
        let d = &v.d;
        let mut names = HashMap::new();
        for o in d.accounts.iter().chain(d.by_account.iter().map(|(o, _)| o)) {
            names.entry(o.clone()).or_insert_with(|| s.owner_label(o));
        }
        let product = self.product;
        let samples: Vec<quota_history::Sample> = self
            .history
            .iter()
            .filter(|s| s.product == product)
            .cloned()
            .collect();
        let counts = quota_history::ran_out_counts(&samples, v.start);
        let mut ran_out = HashMap::new();
        for (o, _) in &d.by_account {
            let key = match o {
                Owner::Account(_, e) | Owner::Email(e) => Some((Product::Claude, e.to_string())),
                Owner::Codex(id) => s
                    .codex
                    .iter()
                    .flat_map(|l| &l.accounts)
                    .find(|a| a.account_id() == &**id)
                    .map(|a| (Product::Codex, a.account_key.clone())),
                Owner::Unknown | Owner::Other => None,
            };
            if let Some(n) = key.and_then(|k| counts.get(&k)) {
                ran_out.insert(o.clone(), *n);
            }
        }
        Labels {
            names,
            ran_out,
            history_since: quota_history::started_at(&samples),
        }
    }

    fn name<'a>(&self, v: &'a View, o: &'a Owner) -> &'a str {
        v.labels.names.get(o).map_or(o.label(), |s| s.as_str())
    }

    // ---------- filter row ----------

    fn filter_row(&self, v: &View, codex_shown: bool, cx: &mut Context<Self>) -> Div {
        let mut row = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px_4()
            .py(px(12.0));
        if codex_shown || self.product == Product::Codex {
            let mut seg = segments();
            // not ✳, which Windows draws as a colour emoji
            for (p, label, id) in [
                (Product::Claude, "✻ Claude", "d-claude"),
                (Product::Codex, "◎ Codex", "d-codex"),
            ] {
                seg = seg.child(segment(id, label, p == self.product).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if this.product != p {
                            this.show(p, cx);
                        }
                    },
                )));
            }
            row = row.child(seg);
        }
        let mut seg = segments();
        for (r, label, id) in [
            (Range::Today, l("Today", "Bugün"), "d-today"),
            (Range::Days7, l("7 days", "7 gün"), "d-7"),
            (Range::Days30, l("30 days", "30 gün"), "d-30"),
            (Range::Days90, l("90 days", "90 gün"), "d-90"),
        ] {
            seg = seg.child(
                segment(id, label, r == self.filter.range).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if this.filter.range != r {
                            this.filter.range = r;
                            this.changed(cx);
                        }
                    },
                )),
            );
        }
        row = row.child(seg).child(div().flex_1());

        let all_accounts = l("All accounts", "Tüm hesaplar");
        let mut items = vec![(
            all_accounts.to_string(),
            self.filter.account.is_none(),
            Pick::Account(None),
        )];
        for o in &v.d.accounts {
            // the folded tail can't be picked: it is no one account
            if *o == Owner::Other {
                continue;
            }
            items.push((
                self.name(v, o).to_string(),
                self.filter.account.as_ref() == Some(o),
                Pick::Account(Some(o.clone())),
            ));
        }
        let label = match &self.filter.account {
            Some(o) => self.name(v, o).to_string(),
            None => all_accounts.to_string(),
        };
        row = row.child(self.dropdown(Menu::Account, label, items, cx));

        let all_projects = l("All projects", "Tüm projeler");
        let mut items = vec![(
            all_projects.to_string(),
            self.filter.project.is_none(),
            Pick::Project(None),
        )];
        for p in &v.d.projects {
            items.push((
                project_name(p).to_string(),
                self.filter.project.as_ref() == Some(p),
                Pick::Project(Some(p.clone())),
            ));
        }
        let label = match &self.filter.project {
            Some(p) => project_label(p).to_string(),
            None => all_projects.to_string(),
        };
        row.child(self.dropdown(Menu::Project, label, items, cx))
    }

    /// A button that opens a list of choices below it.
    fn dropdown(
        &self,
        which: Menu,
        label: String,
        items: Vec<(String, bool, Pick)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (id, list_id, item_id) = match which {
            Menu::Account => ("dd-account", "dd-account-list", "dd-account-item"),
            Menu::Project => ("dd-project", "dd-project-list", "dd-project-item"),
        };
        let open = self.menu == Some(which);
        let button = div()
            .id(id)
            .flex()
            .items_center()
            .gap_1p5()
            .max_w(px(190.0))
            .px(px(10.0))
            .py(px(4.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(c(t().hairline))
            .bg(c(t().card))
            .cursor_pointer()
            .text_color(c(if open { t().text } else { t().secondary }))
            .hover(|d| d.text_color(c(t().text)))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .line_clamp(1)
                    .text_ellipsis()
                    .child(label),
            )
            .child(div().text_size(px(9.0)).child("▼"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.menu = if this.menu == Some(which) {
                    None
                } else {
                    Some(which)
                };
                cx.notify();
            }));
        let mut wrap = div().relative().min_w(px(80.0)).child(button);
        if open {
            let mut list = div()
                .id(list_id)
                .absolute()
                .top(px(30.0))
                .right_0()
                .min_w(px(200.0))
                .max_w(px(340.0))
                .max_h(px(320.0))
                .overflow_y_scroll()
                .py_1()
                .bg(c(t().card))
                .border_1()
                .border_color(c(t().hairline))
                .rounded(px(8.0))
                .shadow_lg()
                .occlude();
            for (i, (text, selected, pick)) in items.into_iter().enumerate() {
                list = list.child(
                    div()
                        .id((item_id, i))
                        .px_3()
                        .py(px(5.0))
                        .cursor_pointer()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_color(c(if selected { t().text } else { t().secondary }))
                        .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .hover(|d| d.bg(c(t().hover)).text_color(c(t().text)))
                        .child(text)
                        .on_click(cx.listener(move |this, _, _, cx| this.pick(pick.clone(), cx))),
                );
            }
            wrap = wrap.child(deferred(list).with_priority(2));
        }
        wrap
    }

    // ---------- tiles ----------

    fn tiles(&self, v: &View) -> Div {
        let d = &v.d;
        let tot = &d.total;
        let range = self.filter.range;
        let delta = d.prev_cost.filter(|p| *p > 0.0).map(|prev| {
            let pct = (tot.cost - prev) / prev * 100.0;
            let arrow = if pct >= 0.0 { "▲" } else { "▼" };
            let pct = pct.abs();
            let vs = match range {
                Range::Today => l("vs yesterday", "düne göre").to_string(),
                r => {
                    let n = r.days();
                    lf!("vs previous {n} days", "önceki {n} güne göre")
                }
            };
            lf!("{vs} {arrow} {pct:.0}%", "{vs} {arrow} %{pct:.0}")
        });
        let now = Local::now();
        let average = match range {
            Range::Today => {
                let hours = now.hour() as f64 + 1.0;
                lf!(
                    "avg. {} an hour",
                    "saatte ort. {}",
                    format_tokens((tot.tokens() as f64 / hours) as u64)
                )
            }
            r => {
                // count only the days there is data for
                let since = d
                    .data_since
                    .and_then(|t| Local.timestamp_opt(t, 0).earliest())
                    .map(|t| t.date_naive());
                let n = details::average_days(r, now.date_naive(), since);
                lf!(
                    "avg. {} a day",
                    "günde ort. {}",
                    format_tokens(tot.tokens() / n as u64)
                )
            }
        };
        let busiest = d.busiest.as_ref().map(|(label, n)| match range {
            Range::Today => lf!(
                "busiest hour: {label} · {}",
                "en yoğun saat: {label} · {}",
                group(*n)
            ),
            _ => lf!(
                "busiest day: {label} · {}",
                "en yoğun gün: {label} · {}",
                group(*n)
            ),
        });
        let share = if tot.tokens() > 0 {
            tot.cache_read as f64 * 100.0 / tot.tokens() as f64
        } else {
            0.0
        };
        div()
            .flex()
            .gap(px(10.0))
            .child(tile(
                l("Cost (at API prices)", "Maliyet (API fiyatıyla)"),
                format_usd(tot.cost),
                delta,
            ))
            .child(tile(
                l("Tokens", "Token"),
                format_tokens(tot.tokens()),
                Some(average),
            ))
            .child(tile(l("Requests", "İstek"), group(tot.requests), busiest))
            .child(tile(
                l("Cache reads", "Önbellekten okuma"),
                lf!("{share:.0}%", "%{share:.0}"),
                (d.cache_saved > 0.0).then(|| {
                    lf!(
                        "caching saved ≈ {}",
                        "önbelleğin kazandırdığı ≈ {}",
                        format_usd(d.cache_saved)
                    )
                }),
            ))
    }

    // ---------- tables ----------

    fn by_model(&self, v: &View) -> Div {
        let d = &v.d;
        let mut table = th(
            l("Model", "Model"),
            &[
                (l("Cost", "Maliyet"), COST_W),
                (l("Tokens", "Token"), NUM_W),
                (l("Share", "Pay"), SHARE_W),
            ],
        );
        for (name, tot) in &d.by_model {
            let short = name.strip_prefix("claude-").unwrap_or(name).to_string();
            let unpriced = tot.unpriced >= tot.requests && tot.cost == 0.0;
            table = table.child(tr(
                None,
                short,
                vec![
                    Cell::Text(
                        if unpriced {
                            l("unpriced", "fiyatsız").to_string()
                        } else {
                            format_usd(tot.cost)
                        },
                        COST_W,
                    ),
                    Cell::Text(format_tokens(tot.tokens()), NUM_W),
                    Cell::Bar(ratio(tot.cost, d.total.cost), SHARE_W),
                ],
            ));
        }
        card(l("By model", "Modele göre"), None).child(table)
    }

    fn by_account(&self, v: &View) -> Div {
        let d = &v.d;
        let mut table = th(
            l("Account", "Hesap"),
            &[
                (l("Cost", "Maliyet"), COST_W),
                (l("Requests", "İstek"), NUM_W),
                (l("5h ran out", "5h tükendi"), RAN_OUT_W),
            ],
        );
        for (o, tot) in &d.by_account {
            let slot = d.accounts.iter().position(|a| a == o);
            let color = slot.map_or(c(OTHER), |i| slot_color(i, o));
            let ran_out = match v.labels.ran_out.get(o) {
                Some(&n) if n > 0 => lf!("{n}×", "{n} kez"),
                _ => "—".to_string(),
            };
            table = table.child(tr(
                Some(color),
                self.name(v, o).to_string(),
                vec![
                    Cell::Text(format_usd(tot.cost), COST_W),
                    Cell::Text(group(tot.requests), NUM_W),
                    Cell::Text(ran_out, RAN_OUT_W),
                ],
            ));
        }
        let note = match v.labels.history_since {
            Some(since) => lf!(
                "5h ran out: 5-hour windows that reached 100%, counting since {}.",
                "5h tükendi: %100'e ulaşan 5 saatlik pencereler, {} tarihinden beri.",
                date_label(since)
            ),
            None => l(
                "5h ran out: counting starts with the next quota reading.",
                "5h tükendi: sayım bir sonraki kota okumasıyla başlar.",
            )
            .to_string(),
        };
        card(l("By account", "Hesaba göre"), None)
            .child(table)
            .child(note_line(note))
    }

    fn by_project(&self, v: &View) -> Div {
        let d = &v.d;
        let mut table = th(
            l("Project", "Proje"),
            &[
                (l("Cost", "Maliyet"), COST_W),
                (l("Sessions", "Oturum"), NUM_W),
                (l("Share", "Pay"), SHARE_W),
            ],
        );
        for (p, tot, sessions) in &d.by_project {
            table = table.child(tr(
                None,
                project_label(p).to_string(),
                vec![
                    Cell::Text(format_usd(tot.cost), COST_W),
                    Cell::Text(group(*sessions as u64), NUM_W),
                    Cell::Bar(ratio(tot.cost, d.total.cost), SHARE_W),
                ],
            ));
        }
        card(l("By project", "Projeye göre"), None)
            .child(table)
            .child(note_line(l(
                "By the folder each session ran in.",
                "Oturumun çalıştığı klasöre göre.",
            )))
    }
}

impl Render for DetailsRoot {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::theme::sync(cx);
        let inputs = self.inputs(self.state.read(cx));
        if needs_rebuild(self.view.as_ref().map(|v| &v.inputs), &inputs) {
            self.view = Some(Rc::new(self.build_view(inputs)));
            self.labels_stale = true;
        }
        if self.labels_stale
            && let Some(v) = self.view.clone()
        {
            let labels = self.labels(self.state.read(cx), &v);
            drop(v);
            if let Some(v) = self.view.as_mut() {
                Rc::make_mut(v).labels = labels;
            }
            self.labels_stale = false;
        }
        let Some(v) = self.view.clone() else {
            return div();
        };
        let (codex_shown, scanning) = {
            let s = self.state.read(cx);
            (s.codex_shown(), s.usage_scanning || !s.usage_scanned_once)
        };

        let filter = self.filter_row(&v, codex_shown, cx);
        let mut body = div()
            .id("details-body")
            .flex_1()
            .overflow_y_scroll()
            .px_4()
            .pb_4();
        if v.no_records {
            body = body.child(
                div()
                    .py_8()
                    .flex()
                    .justify_center()
                    .text_size(px(13.0))
                    .text_color(c(t().tertiary))
                    .child(match (scanning, self.product) {
                        (true, Product::Claude) => l(
                            "Scanning Claude Code transcripts…",
                            "Claude Code transkriptleri taranıyor…",
                        ),
                        (true, Product::Codex) => {
                            l("Scanning Codex logs…", "Codex kayıtları taranıyor…")
                        }
                        (false, _) => l("No usage recorded yet.", "Henüz kullanım kaydı yok."),
                    }),
            );
        } else {
            body = body.child(self.tiles(&v));
            if let Some(since) = v.d.data_since.filter(|t| *t > v.start) {
                body = body.child(note_line(lf!(
                    "Data from {}.",
                    "{} tarihinden itibaren veri var.",
                    date_label(since)
                )));
            }
            // block children, spaced by their top margins
            body = body
                .child(self.chart(&v, cx).mt(px(GAP)))
                .child(pair(self.by_model(&v), self.by_account(&v)).mt(px(GAP)))
                .child(pair(self.by_project(&v), self.heatmap(&v, cx)).mt(px(GAP)))
                .child(
                    card(l("Token split", "Token dağılımı"), None)
                        .child(token_split(&v.d.total, 10.0))
                        .mt(px(GAP)),
                );
        }

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(c(t().bg))
            .font_family(UI_FONT)
            .text_size(px(12.0))
            .text_color(c(t().text))
            // beside macOS's traffic lights the title bar is see-through
            .when(crate::TRANSPARENT_TITLEBAR, |d| d.pt(px(28.0)))
            .child(filter)
            .child(body)
            .when(self.menu.is_some(), |d| {
                // a click anywhere else closes the open menu
                d.child(
                    deferred(
                        div()
                            .id("menu-backdrop")
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .occlude()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.menu = None;
                                    cx.notify();
                                }),
                            ),
                    )
                    .with_priority(1),
                )
            })
    }
}

// ---------- pieces ----------

/// An account's colour by its place in `Details::accounts`, so it stays the same
/// whatever the range or the sort order of a table.
fn slot_color(slot: usize, o: &Owner) -> Hsla {
    if *o == Owner::Other {
        c(OTHER)
    } else {
        c(t().series[slot % t().series.len()])
    }
}

fn project_label(p: &str) -> &str {
    if p.is_empty() {
        l("no project", "proje yok")
    } else {
        project_name(p)
    }
}

/// "16 Nov" for a Unix time, in local time.
fn date_label(t: i64) -> String {
    Local
        .timestamp_opt(t, 0)
        .earliest()
        .map(|d| day_label(d.date_naive()))
        .unwrap_or_default()
}

fn ratio(part: f64, whole: f64) -> f64 {
    if whole > 0.0 {
        (part / whole).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn swatch(color: Hsla, size: f32) -> Div {
    div()
        .flex_shrink_0()
        .size(px(size))
        .rounded(px(2.0))
        .bg(color)
}

fn segments() -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .p(px(2.0))
        .rounded(px(8.0))
        .bg(c(t().track))
}

fn segment(id: &'static str, label: &'static str, selected: bool) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .px(px(12.0))
        .py(px(4.0))
        .rounded(px(6.0))
        .whitespace_nowrap()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(if selected { t().text } else { t().secondary }))
        .when(selected, |d| d.bg(c(t().raised)).shadow_sm())
        .when(!selected, |d| {
            d.cursor_pointer().hover(|d| d.text_color(c(t().text)))
        })
        .child(label)
}

fn tile(label: &str, value: String, detail: Option<String>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .px(px(12.0))
        .py(px(10.0))
        .rounded(px(10.0))
        .bg(c(t().card))
        .border_1()
        .border_color(c(t().hairline))
        .child(
            text_line(label.to_string())
                .text_size(px(11.0))
                .text_color(c(t().secondary)),
        )
        .child(
            div()
                .mt(px(2.0))
                .text_size(px(22.0))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .child(value),
        )
        .child(
            text_line(detail.unwrap_or_default())
                .mt(px(2.0))
                .h(px(15.0))
                .text_size(px(11.0))
                .text_color(c(t().secondary)),
        )
}

fn card(title: impl Into<SharedString>, trailing: Option<String>) -> Div {
    div()
        .p(px(12.0))
        .rounded(px(10.0))
        .bg(c(t().card))
        .border_1()
        .border_color(c(t().hairline))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .mb(px(8.0))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .whitespace_nowrap()
                        .child(title.into()),
                )
                .child(div().flex_1())
                .when_some(trailing, |d, text| {
                    d.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(c(t().tertiary))
                            .whitespace_nowrap()
                            .child(text),
                    )
                }),
        )
}

/// Two cards side by side, sharing the width.
fn pair(a: Div, b: Div) -> Div {
    div()
        .flex()
        .gap(px(10.0))
        .child(a.flex_1().min_w_0())
        .child(b.flex_1().min_w_0())
}

fn note_line(text: impl Into<SharedString>) -> Div {
    div()
        .mt(px(6.0))
        .text_size(px(11.0))
        .text_color(c(t().tertiary))
        .child(text.into())
}

/// Text cut short with an ellipsis; it must sit in a flex row. One wrapped line rather
/// than `whitespace_nowrap`: gpui keeps a nowrap text's first measurement, taken before
/// the width is known, so it would be clipped instead.
fn truncated(text: String) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .line_clamp(1)
        .text_ellipsis()
        .child(text)
}

/// One line of text, cut short when it doesn't fit.
fn text_line(text: String) -> Div {
    div().flex().child(truncated(text))
}

enum Cell {
    Text(String, f32),
    /// A share from 0 to 1, drawn as a small bar.
    Bar(f64, f32),
}

/// A table's header row; the rows follow as children.
fn th(first: &str, cols: &[(&str, f32)]) -> Div {
    let mut row = div()
        .flex()
        .items_center()
        .py(px(4.0))
        .border_b_1()
        .border_color(c(t().row))
        .text_size(px(10.5))
        .text_color(c(t().tertiary))
        .child(div().flex_1().min_w_0().child(first.to_string()));
    for (head, w) in cols {
        row = row.child(
            div()
                .w(px(*w))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .whitespace_nowrap()
                .child(head.to_string()),
        );
    }
    div().child(row)
}

/// A table row: the name, after an optional colour swatch, takes what the fixed-width
/// cells leave.
fn tr(color: Option<Hsla>, name: String, cells: Vec<Cell>) -> Div {
    let mut row = div()
        .flex()
        .items_center()
        .py(px(4.0))
        .border_b_1()
        .border_color(c(t().row))
        .when_some(color, |d, color| d.child(swatch(color, 8.0).mr(px(6.0))))
        .child(truncated(name).pr_2());
    for cell in cells {
        row = row.child(match cell {
            Cell::Text(text, w) => div()
                .w(px(w))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .whitespace_nowrap()
                .child(text),
            Cell::Bar(share, w) => div().w(px(w)).flex_shrink_0().pl(px(10.0)).child(
                div()
                    .w_full()
                    .h(px(4.0))
                    .rounded(px(2.0))
                    .bg(c(t().track))
                    .child(
                        div()
                            .h_full()
                            .w(relative(share as f32))
                            .rounded(px(2.0))
                            .bg(c(t().series[0])),
                    ),
            ),
        });
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs() -> Inputs {
        Inputs {
            product: Product::Claude,
            records: Arc::new(Vec::new()),
            prices: Arc::new(PriceBook::default()),
            order: vec![Owner::Account(1, "a@x.dev".into())],
            range: Range::Days30,
            account: None,
            project: None,
            day: NaiveDate::from_ymd_opt(2026, 12, 16).unwrap(),
        }
    }

    #[test]
    fn rebuilds_only_when_an_input_changes() {
        let a = inputs();
        assert!(needs_rebuild(None, &a));
        // a notify that changed nothing else (an account reload, a hover)
        assert!(!needs_rebuild(Some(&a), &a.clone()));

        let changed: Vec<fn(&mut Inputs)> = vec![
            // a new scan: equal content, new list
            |i| i.records = Arc::new(Vec::new()),
            |i| i.prices = Arc::new(PriceBook::default()),
            |i| i.order.push(Owner::Account(2, "b@x.dev".into())),
            |i| i.product = Product::Codex,
            |i| i.range = Range::Days7,
            |i| i.account = Some(Owner::Account(1, "a@x.dev".into())),
            |i| i.project = Some("/w/swapbar".into()),
            |i| i.day = i.day.succ_opt().unwrap(),
        ];
        for change in changed {
            let mut b = a.clone();
            change(&mut b);
            assert!(needs_rebuild(Some(&a), &b));
        }
    }
}
