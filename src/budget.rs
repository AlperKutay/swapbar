//! Local estimates only. Console credits can be shared with other keys and devices.
use chrono::{DateTime, Datelike, Local};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::attribution::Owner;
use crate::i18n::l;
use crate::pricing::PriceBook;
use crate::settings::Prefs;
use crate::usage::{Rec, day_start};
use crate::{AppState, dialog, lf};

pub const BILLING: &str = "https://platform.claude.com/spending/billing";
pub const LIMITS: &str = "https://platform.claude.com/spending/spend-limits";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    monthly_cents: Option<u64>,
    balance: Option<Balance>,
    warned: Option<(i64, u8)>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Balance {
    cents: u64,
    at: i64,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Reading {
    pub spent: f64,
    pub limit: Option<f64>,
    pub credit: Option<f64>,
    pub expired: bool,
    pub partial: bool,
    month: i64,
}

impl Reading {
    pub fn used_pct(self) -> Option<f64> {
        self.limit.map(|cap| (100.0 * self.spent / cap).min(100.0))
    }

    pub fn summary(self) -> String {
        let spent = self.spent;
        let mut line = lf!("This month ≈ ${spent:.2}", "Bu ay ≈ ${spent:.2}");
        if let Some(cap) = self.limit {
            let diff = ((cap - spent) * 100.0).round() / 100.0;
            if diff < 0.0 {
                line += &lf!(" · ${:.2} over budget", " · Bütçe ${:.2} aşıldı", -diff);
            } else {
                line += &lf!(
                    " · ${diff:.2} of budget left",
                    " · Bütçeden ${diff:.2} kaldı"
                );
            }
        }
        if self.partial {
            line += l(" · partial", " · eksik");
        }
        line
    }

    pub fn credit_label(self) -> Option<String> {
        if self.expired {
            return Some(
                l(
                    "Update the balance from Console",
                    "Bakiyeyi Console’dan güncelle",
                )
                .into(),
            );
        }
        let credit = self.credit.filter(|_| !self.partial)?;
        Some(lf!(
            "Estimated credit left ≈ ${credit:.2}",
            "Tahmini bakiye ≈ ${credit:.2}"
        ))
    }

    fn alert(self, plan: &mut Plan, low: u32) -> Option<&'static str> {
        let used = self.used_pct()?;
        let level = if used >= 100.0 {
            2
        } else if used >= 100.0 - low as f64 {
            1
        } else {
            return None;
        };
        if plan
            .warned
            .is_some_and(|(m, previous)| m == self.month && previous >= level)
        {
            return None;
        }
        plan.warned = Some((self.month, level));
        Some(if level == 2 {
            l("Monthly API budget reached", "Aylık API bütçesine ulaşıldı")
        } else {
            l(
                "Monthly API budget running low",
                "Aylık API bütçesi azalıyor",
            )
        })
    }
}

// Use calendar months here. The usage table's "month" is a rolling 30 days.
pub fn calculate(
    recs: &[Rec],
    prices: &PriceBook,
    prefs: &Prefs,
    now: DateTime<Local>,
) -> HashMap<String, Reading> {
    let month = day_start(&Local, now.date_naive().with_day(1).unwrap());
    let mut readings = HashMap::new();
    for (email, plan) in &prefs.api_budgets {
        // The transcript scanner only retains 31 days. Never let a balance rise
        // as old requests drop out of that window.
        let credit = plan
            .balance
            .filter(|b| (0..30 * 86400).contains(&now.timestamp().saturating_sub(b.at)))
            .map(|b| b.cents as f64 / 100.0);
        readings.insert(
            email.clone(),
            Reading {
                month,
                limit: plan
                    .monthly_cents
                    .filter(|&n| n > 0)
                    .map(|n| n as f64 / 100.0),
                credit,
                expired: credit.is_none() && plan.balance.is_some(),
                ..Default::default()
            },
        );
    }
    let mut rates = HashMap::new();
    for r in recs {
        let Owner::Account(_, email) = &r.owner else {
            continue;
        };
        if r.t > now.timestamp() {
            continue;
        }
        let email = email.as_ref();
        let since = prefs
            .api_budgets
            .get(email)
            .and_then(|p| p.balance)
            .is_some_and(|b| r.t > b.at);
        if r.t < month && !since {
            continue;
        }
        if !readings.contains_key(email) {
            readings.insert(
                email.to_owned(),
                Reading {
                    month,
                    ..Default::default()
                },
            );
        }
        let reading = readings.get_mut(email).unwrap();
        let rate = *rates.entry(&r.m).or_insert_with(|| prices.lookup(&r.m));
        let Some(cost) = rate.filter(|_| !r.inc).map(|rate| r.cost(rate)) else {
            reading.partial = true;
            continue;
        };
        if r.t >= month {
            reading.spent += cost;
        }
        if since && let Some(credit) = &mut reading.credit {
            *credit = (*credit - cost).max(0.0);
        }
    }
    readings
}

impl AppState {
    pub fn api_reading(&self, acc: &crate::cswap::Account) -> Option<Reading> {
        (acc.is_api_key() && self.usage_scanned_once).then(|| {
            self.api_readings
                .get(&acc.email)
                .copied()
                .unwrap_or_default()
        })
    }

    pub fn check_budgets(&mut self) {
        if !self.usage_scanned_once || !self.prefs.notify_low {
            return;
        }
        let Some(list) = &self.accounts else { return };
        let mut changed = false;
        for acc in list.accounts.iter().filter(|a| a.is_api_key()) {
            let Some(plan) = self.prefs.api_budgets.get_mut(&acc.email) else {
                continue;
            };
            let Some(reading) = self.api_readings.get(&acc.email) else {
                continue;
            };
            if let Some(title) = reading.alert(plan, self.prefs.low_quota_pct) {
                let body = format!("{} · {}", acc.name(), reading.summary());
                crate::notify::post(&format!("api-budget-{}", acc.number), title, &body, None);
                changed = true;
            }
        }
        if changed {
            self.prefs.save();
        }
    }
}

#[derive(Clone, Copy)]
pub enum Field {
    Balance,
    Budget,
}

fn parse_cents(text: &str) -> Option<u64> {
    let text = text.trim();
    let (whole, frac) = text.split_once(['.', ',']).unwrap_or((text, ""));
    if whole.is_empty()
        || frac.len() > 2
        || !whole
            .bytes()
            .chain(frac.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    format!("{whole}{frac:0<2}").parse().ok()
}

pub fn edit(cx: &mut gpui::App, n: u32, field: Field) {
    let Some(acc) = crate::account(cx, n).filter(|a| a.is_api_key()) else {
        return;
    };
    let prefs = &cx.global::<crate::Globals>().state.read(cx).prefs;
    let current = prefs
        .api_budgets
        .get(&acc.email)
        .and_then(|p| p.monthly_cents);
    let (title, message, initial) = match field {
        Field::Balance => (
            l("Current credit (USD)", "Güncel bakiye (USD)"),
            l(
                "Enter the balance shown in Console. For 30 days, Swapbar subtracts estimated usage of this key on this device. Update after a top-up or other usage. Leave blank to clear.",
                "Console’daki bakiyeyi gir. Swapbar 30 gün boyunca bu anahtarın bu cihazdaki tahmini harcamasını düşer. Yükleme veya başka kullanım sonrası güncelle. Silmek için boş bırak.",
            ),
            String::new(),
        ),
        Field::Budget => (
            l("Monthly API budget (USD)", "Aylık API bütçesi (USD)"),
            l(
                "Estimated spend on this device since the first of the month. Low quota notifications warn you near and at the budget. Requests continue. Set a hard limit in Console. Leave blank to remove.",
                "Ay başından beri bu cihazdaki tahmini harcama izlenir. Düşük kota bildirimleri açıkken bütçeye yaklaşınca ve ulaşınca uyarı alırsın. İstekler devam eder. Kesin limiti Console’da ayarla. Kaldırmak için boş bırak.",
            ),
            current
                .map(|c| format!("{}.{:02}", c / 100, c % 100))
                .unwrap_or_default(),
        ),
    };
    let prompt = dialog::Alert::confirm(
        format!("{title} · {}", acc.name()),
        message,
        l("Save", "Kaydet"),
    )
    .with_input(initial, "25.00");
    dialog::ask(cx, prompt, move |answer, cx| {
        let Some(input) = answer else { return };
        let cents = parse_cents(&input).filter(|&v| v > 0 || matches!(field, Field::Balance));
        if !input.trim().is_empty() && cents.is_none() {
            let alert = dialog::Alert::confirm(
                l("Invalid amount", "Geçersiz tutar"),
                l(
                    "Use a USD amount such as 25.50. A budget must be above zero.",
                    "25,50 gibi bir USD tutarı gir. Bütçe sıfırdan büyük olmalı.",
                ),
                l("Try again", "Tekrar dene"),
            );
            dialog::ask(cx, alert, move |retry, cx| {
                if retry.is_some() {
                    edit(cx, n, field);
                }
            });
            return;
        }
        crate::update_prefs(cx, |prefs| {
            let plan = prefs.api_budgets.entry(acc.email.clone()).or_default();
            match field {
                Field::Balance => {
                    plan.balance = cents.map(|cents| Balance {
                        cents,
                        at: Local::now().timestamp(),
                    })
                }
                Field::Budget if plan.monthly_cents != cents => {
                    plan.monthly_cents = cents;
                    plan.warned = None;
                }
                Field::Budget => {}
            }
            if plan.monthly_cents.is_none() && plan.balance.is_none() {
                prefs.api_budgets.remove(&acc.email);
            }
        });
        let state = cx.global::<crate::Globals>().state.clone();
        state.update(cx, |s, cx| {
            s.api_readings = calculate(&s.records, &s.prices, &s.prefs, Local::now());
            s.check_budgets();
            cx.notify();
        });
        crate::update_title(cx);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attribution::{Attribution, Source};
    use chrono::TimeZone;

    #[test]
    fn amounts_support_both_decimal_separators() {
        assert_eq!(parse_cents(" 25,50 "), Some(2550));
        assert_eq!(parse_cents("3.2"), Some(320));
        assert_eq!(parse_cents("20"), Some(2000));
        assert_eq!(parse_cents("0"), Some(0));
        for bad in [
            "",
            "-1",
            "NaN",
            "0.123",
            "1,2.3",
            "1e6",
            "9999999999999999999999",
        ] {
            assert_eq!(parse_cents(bad), None);
        }
    }

    fn record(t: i64, email: &str) -> Rec {
        Rec {
            k: 0,
            t,
            m: "claude-opus-5-5".into(),
            i: 1_000_000,
            cr: 0,
            cc: 0,
            c1: 0,
            o: 0,
            inc: false,
            p: "".into(),
            sid: 0,
            owner: Owner::Account(1, email.into()),
        }
    }

    #[test]
    fn monthly_spend_and_credit_have_separate_start_dates() {
        let now = Local
            .with_ymd_and_hms(2026, 12, 2, 12, 0, 0)
            .single()
            .unwrap();
        let start = day_start(&Local, now.date_naive().with_day(1).unwrap());
        let mut prefs = Prefs::default();
        prefs.api_budgets.insert(
            "api".into(),
            Plan {
                monthly_cents: Some(1000),
                balance: Some(Balance {
                    cents: 1500,
                    at: start - 10,
                }),
                warned: None,
            },
        );
        let rows = [
            record(start - 11, "api"),
            record(start - 1, "api"),
            record(start, "api"),
            record(start, "other"),
        ];
        let readings = calculate(&rows, &PriceBook::default(), &prefs, now);
        let r = readings["api"];
        assert_eq!(r.credit, Some(7.0));
        assert_eq!(r.spent, 4.0);
        assert_eq!(r.used_pct(), Some(40.0));
        assert_eq!(readings["other"].limit, None);
        let next = calculate(
            &rows,
            &PriceBook::default(),
            &prefs,
            now + chrono::Duration::days(31),
        );
        assert!(next["api"].expired);
        assert_eq!(next["api"].credit, None);
        assert_eq!(next["api"].spent, 0.0);
    }

    #[test]
    fn partial_usage_is_flagged_and_credit_never_goes_negative() {
        let now = Local::now();
        let t = now.timestamp();
        let mut prefs = Prefs::default();
        prefs.api_budgets.insert(
            "api".into(),
            Plan {
                monthly_cents: Some(100),
                balance: Some(Balance {
                    cents: 150,
                    at: t - 5,
                }),
                warned: None,
            },
        );
        let rows = [
            record(t, "api"),
            Rec {
                inc: true,
                ..record(t, "api")
            },
            Rec {
                m: "unknown".into(),
                ..record(t, "api")
            },
        ];
        let r = calculate(&rows, &PriceBook::default(), &prefs, now)["api"];
        assert!(r.partial);
        assert_eq!(r.credit, Some(0.0));
        assert_eq!(r.spent, 4.0);
        assert_eq!(r.used_pct(), Some(100.0));
    }

    #[test]
    fn budget_alerts_survive_restarts_and_reset_each_month() {
        let mut plan = Plan::default();
        let mut r = Reading {
            month: 1,
            spent: 84.0,
            limit: Some(100.0),
            ..Default::default()
        };
        assert!(r.alert(&mut plan, 15).is_none());
        r.spent = 85.0;
        assert!(r.alert(&mut plan, 15).is_some());
        let mut plan: Plan = serde_json::from_str(&serde_json::to_string(&plan).unwrap()).unwrap();
        assert!(r.alert(&mut plan, 15).is_none());
        r.spent = 100.0;
        assert!(r.alert(&mut plan, 15).is_some());
        assert!(r.alert(&mut plan, 15).is_none());
        r.month = 2;
        assert!(r.alert(&mut plan, 15).is_some());
    }

    #[test]
    fn a_reused_slot_does_not_charge_old_activity_to_a_new_key() {
        let owners = Attribution::from_parts(
            r#"{"activeAccountNumber":1,"accounts":{"1":{"email":"api","kind":"api_key","added":"1970-01-01T00:00:05Z"}}}"#,
            "",
        );
        assert_eq!(owners.owner(&Source::Default, 4), Owner::Unknown);
        assert_eq!(
            owners.owner(&Source::Default, 5),
            Owner::Account(1, "api".into())
        );
    }
}
