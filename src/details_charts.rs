//! The usage details window's daily cost chart and its weekday x hour heatmap.

use gpui::{
    Context, Div, FontWeight, Hsla, ParentElement, Styled, deferred, div, prelude::*, px, relative,
};

use super::{DetailsRoot, View, c, card, note_line, slot_color, swatch, t};
use crate::details::Range;
use crate::i18n::l;
use crate::lf;
use crate::usage::format_usd;

/// Plot height of the daily chart, and the room above it for the top gridline's label.
const PLOT_H: f32 = 150.0;
const PLOT_TOP: f32 = 16.0;

impl DetailsRoot {
    // ---------- daily chart ----------

    pub(super) fn chart(&self, v: &View, cx: &mut Context<Self>) -> Div {
        let d = &v.d;
        let n = d.buckets.len().max(1);
        let sums: Vec<f64> = d
            .buckets
            .iter()
            .map(|b| b.per_account.iter().sum())
            .collect();
        let top = nice_ceiling(sums.iter().copied().fold(0.0, f64::max));
        let (title, trailing) = match self.filter.range {
            Range::Today => (
                l("Hourly cost · by account", "Saatlik maliyet · hesaba göre"),
                l("today", "bugün").to_string(),
            ),
            r => {
                let n = r.days();
                (
                    l("Daily cost · by account", "Günlük maliyet · hesaba göre"),
                    lf!("last {n} days", "son {n} gün"),
                )
            }
        };

        // the legend: accounts with any cost in this view, in colour order
        let mut legend = div()
            .flex()
            .flex_wrap()
            .gap_x(px(14.0))
            .gap_y(px(2.0))
            .mb(px(6.0))
            .text_size(px(11.0))
            .text_color(c(t().secondary));
        for (i, o) in d.accounts.iter().enumerate() {
            if d.buckets.iter().any(|b| b.per_account[i] > 0.0) {
                legend = legend.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(swatch(slot_color(i, o), 9.0))
                        .child(self.name(v, o).to_string()),
                );
            }
        }

        let mut plot = div().relative().w_full().h(px(PLOT_TOP + PLOT_H));
        for f in [0.5f32, 1.0] {
            let y = PLOT_TOP + PLOT_H * (1.0 - f);
            plot = plot.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(y))
                    .h(px(1.0))
                    .bg(c(t().grid)),
            );
        }
        let radius: f32 = if n > 40 { 2.0 } else { 4.0 };
        let mut bars = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(PLOT_TOP))
            .h(px(PLOT_H))
            .flex();
        for (i, b) in d.buckets.iter().enumerate() {
            let hovered = self.hover_bar == Some(i);
            let segs: Vec<(f32, Hsla)> = b
                .per_account
                .iter()
                .enumerate()
                .map(|(slot, v)| ((PLOT_H as f64 * v / top) as f32, slot))
                .filter(|(h, _)| *h >= 1.0)
                .map(|(h, slot)| (h, slot_color(slot, &d.accounts[slot])))
                .collect();
            // slot 0 at the bottom: the column stacks from the top down
            let mut stack = div()
                .w(relative(0.72))
                .max_w(px(44.0))
                .flex()
                .flex_col()
                .gap(px(2.0));
            let last = segs.len().saturating_sub(1);
            for (k, (h, color)) in segs.iter().enumerate().rev() {
                let h = (h - 2.0).max(1.0);
                let r = radius.min(h / 2.0);
                let small = 2.0f32.min(h / 2.0);
                let (top_r, bottom_r) = (
                    if k == last { r } else { small },
                    if k == 0 { r } else { small },
                );
                stack = stack.child(
                    div()
                        .w_full()
                        .h(px(h))
                        .bg(*color)
                        .rounded_t(px(top_r))
                        .rounded_b(px(bottom_r)),
                );
            }
            bars = bars.child(
                div()
                    .id(("bar", i))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .items_center()
                    .rounded(px(3.0))
                    .when(hovered, |d| d.bg(c(t().hover)))
                    .child(stack)
                    .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                        if *on {
                            this.hover_bar = Some(i);
                        } else if this.hover_bar == Some(i) {
                            this.hover_bar = None;
                        }
                        cx.notify();
                    })),
            );
        }
        plot = plot.child(bars);
        // the gridlines' amounts, over the bars so a tall first bar can't hide them
        for f in [0.5f32, 1.0] {
            let y = PLOT_TOP + PLOT_H * (1.0 - f);
            plot = plot.child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(y - 15.0))
                    .px(px(2.0))
                    .rounded(px(3.0))
                    .bg(c(t().card))
                    .text_size(px(10.0))
                    .text_color(c(t().tertiary))
                    .child(axis_usd(top * f as f64)),
            );
        }
        if let Some(i) = self.hover_bar.filter(|i| *i < d.buckets.len()) {
            plot = plot.child(deferred(self.bar_tip(v, i, n)).with_priority(1));
        }

        // x labels under their bars: every fifth (every tenth of 90 days, each of 7),
        // starting at the bar's left edge like the mockup, or centred under a wide bar
        let step = match n {
            0..=7 => 1,
            8..=45 => 5,
            _ => 10,
        };
        let mut labels = div().relative().w_full().h(px(14.0)).mt(px(3.0));
        for (i, b) in d.buckets.iter().enumerate().step_by(step) {
            let label = div()
                .absolute()
                .top_0()
                .whitespace_nowrap()
                .text_size(px(10.0))
                .text_color(c(t().tertiary));
            labels = labels.child(if step == 1 {
                label
                    .left(relative(i as f32 / n as f32))
                    .w(relative(1.0 / n as f32))
                    .flex()
                    .justify_center()
                    .child(b.label.clone())
            } else {
                label
                    .left(relative((i as f32 + 0.14) / n as f32))
                    .child(b.label.clone())
            });
        }

        card(title, Some(trailing))
            .child(legend)
            .child(plot)
            .child(labels)
    }

    /// The hovered bar's costs per account and in total, beside the bar.
    fn bar_tip(&self, v: &View, i: usize, n: usize) -> Div {
        let d = &v.d;
        let b = &d.buckets[i];
        let mut tip = div()
            .absolute()
            .top(px(PLOT_TOP))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .px(px(9.0))
            .py(px(7.0))
            .rounded(px(6.0))
            .bg(c(t().tip_bg))
            .border_1()
            .border_color(c(t().hairline))
            .shadow_md()
            .text_size(px(11.0))
            .text_color(c(t().tip_text))
            .whitespace_nowrap()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(b.label.clone()),
            );
        // beside the bar, on whichever side has the room
        let at = (i as f32 + 1.0) / n as f32;
        tip = if i * 2 < n {
            tip.left(relative(at)).ml(px(6.0))
        } else {
            tip.right(relative(1.0 - i as f32 / n as f32)).mr(px(6.0))
        };
        let mut total = 0.0;
        for (slot, cost) in b.per_account.iter().enumerate() {
            if *cost <= 0.0 {
                continue;
            }
            total += cost;
            let o = &d.accounts[slot];
            tip = tip.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(swatch(slot_color(slot, o), 8.0))
                    .child(
                        div()
                            .text_color(c(t().tip_secondary))
                            .child(self.name(v, o).to_string()),
                    )
                    .child(div().flex_1().min_w(px(12.0)))
                    .child(format_usd(*cost)),
            );
        }
        if total > 0.0 {
            tip.child(div().font_weight(FontWeight::SEMIBOLD).child(lf!(
                "Total: {}",
                "Toplam: {}",
                format_usd(total)
            )))
        } else {
            tip.child(
                div()
                    .text_color(c(t().tip_secondary))
                    .child(l("No usage", "Kullanım yok")),
            )
        }
    }

    // ---------- heatmap ----------

    pub(super) fn heatmap(&self, v: &View, cx: &mut Context<Self>) -> Div {
        let d = &v.d;
        let max = d.heatmap.iter().flatten().copied().max().unwrap_or(0);
        let names = [
            l("Mon", "Pzt"),
            l("Tue", "Sal"),
            l("Wed", "Çar"),
            l("Thu", "Per"),
            l("Fri", "Cum"),
            l("Sat", "Cmt"),
            l("Sun", "Paz"),
        ];
        let trailing = match self.hover_cell {
            Some((day, hour)) => {
                let n = d.heatmap[day][hour];
                let day = names[day];
                lf!(
                    "{day} {hour:02}:00 · {n} requests",
                    "{day} {hour:02}:00 · {n} istek"
                )
            }
            None => l("requests", "istek sayısı").to_string(),
        };
        let blue = c(t().series[0]);
        let label_w = 28.0;
        let mut head = div()
            .flex()
            .gap(px(2.0))
            .text_size(px(9.5))
            .text_color(c(t().tertiary))
            .child(div().w(px(label_w)).flex_shrink_0());
        for hour in 0..24 {
            head = head.child(div().flex_1().min_w_0().whitespace_nowrap().child(
                if hour % 6 == 0 {
                    hour.to_string()
                } else {
                    String::new()
                },
            ));
        }
        let mut grid = div().flex().flex_col().gap(px(2.0)).child(head);
        for (day, name) in names.iter().enumerate() {
            let mut row = div().flex().items_center().gap(px(2.0)).child(
                div()
                    .w(px(label_w))
                    .flex_shrink_0()
                    .text_size(px(9.5))
                    .text_color(c(t().tertiary))
                    .child(*name),
            );
            for hour in 0..24 {
                let n = d.heatmap[day][hour];
                let a = if max > 0 {
                    0.06 + 0.9 * n as f32 / max as f32
                } else {
                    0.06
                };
                let hovered = self.hover_cell == Some((day, hour));
                row = row.child(
                    div()
                        .id(("hm", day * 24 + hour))
                        .flex_1()
                        .min_w_0()
                        .h(px(13.0))
                        .rounded(px(2.0))
                        .bg(blue.opacity(a))
                        .when(hovered, |d| d.border_1().border_color(c(t().text)))
                        .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                            if *on {
                                this.hover_cell = Some((day, hour));
                            } else if this.hover_cell == Some((day, hour)) {
                                this.hover_cell = None;
                            }
                            cx.notify();
                        })),
                );
            }
            grid = grid.child(row);
        }
        card(l("When I use it", "Ne zaman kullanıyorum"), Some(trailing))
            .child(grid)
            .child(note_line(l("Darker = busier.", "Koyu = yoğun.")))
    }
}

/// The smallest round number (1, 1.5, 2, 2.5, 3, 4, 5, 6 or 8 x 10^k) at or above `v`:
/// the chart's top line.
fn nice_ceiling(v: f64) -> f64 {
    if v <= 0.0 || !v.is_finite() {
        return 1.0;
    }
    let e = 10f64.powf(v.log10().floor());
    [1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0]
        .into_iter()
        .map(|m| m * e)
        .find(|x| *x >= v)
        .unwrap_or(10.0 * e)
}

/// A gridline's label: whole dollars from $10 up, unless there are cents ($12.50, half
/// of a $25 top).
fn axis_usd(v: f64) -> String {
    let whole = (v * 100.0).round() % 100.0 == 0.0;
    if v >= 10.0 && whole {
        let s = format_usd(v.round());
        s.trim_end_matches(".00").to_string()
    } else {
        format_usd(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_tops_are_round() {
        assert_eq!(nice_ceiling(0.0), 1.0);
        assert_eq!(nice_ceiling(48.0), 50.0);
        assert_eq!(nice_ceiling(18.0), 20.0);
        assert_eq!(nice_ceiling(21.0), 25.0);
        assert_eq!(nice_ceiling(2_600.0), 3_000.0);
        assert_eq!(nice_ceiling(100.0), 100.0);
        assert!((nice_ceiling(0.3) - 0.3).abs() < 1e-9);
        assert!((nice_ceiling(0.35) - 0.4).abs() < 1e-9);
        assert_eq!(axis_usd(25.0), "$25");
        assert_eq!(axis_usd(1250.0), "$1,250");
        assert_eq!(axis_usd(2.5), "$2.50");
        assert_eq!(axis_usd(12.5), "$12.50");
        assert_eq!(axis_usd(25.0 * 0.5), "$12.50");
        assert_eq!(axis_usd(10.0), "$10");
        assert_eq!(axis_usd(750.0), "$750");
    }
}
