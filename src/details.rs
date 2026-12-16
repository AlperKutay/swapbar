//! Aggregation behind the usage details window: tiles, the daily cost chart by account,
//! the by-model / by-account / by-project tables and the weekday x hour heatmap, all for
//! one range, account and project filter. Pure data; the window only draws it.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone, Timelike};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::attribution::Owner;
use crate::i18n::l;
use crate::lf;
use crate::pricing::{PriceBook, Rate, normalize_model};
use crate::usage::{Rec, Totals, day_start, project_name};

/// Account colours stop here; the rest fold into one "other" slot.
const MAX_ACCOUNTS: usize = 8;
/// Projects listed before the tail folds into "other (N)".
const MAX_PROJECTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Range {
    Today,
    Days7,
    Days30,
    Days90,
}

impl Range {
    pub fn days(self) -> i64 {
        match self {
            Range::Today => 1,
            Range::Days7 => 7,
            Range::Days30 => 30,
            Range::Days90 => 90,
        }
    }

    /// Unix time of the range's first instant: local midnight, `days - 1` days back.
    pub fn start<Tz: TimeZone>(self, now: DateTime<Tz>) -> i64 {
        day_start(&now.timezone(), first_day(self, now.date_naive()))
    }
}

fn first_day(range: Range, today: NaiveDate) -> NaiveDate {
    today - Duration::days(range.days() - 1)
}

/// The calendar days a daily average divides by: from the first day with data
/// (`data_since`) through today, at most the range's length.
pub fn average_days(range: Range, today: NaiveDate, data_since: Option<NaiveDate>) -> i64 {
    data_since
        .map_or(range.days(), |d| (today - d).num_days() + 1)
        .clamp(1, range.days())
}

#[derive(Debug, Clone)]
pub struct Filter {
    pub range: Range,
    pub account: Option<Owner>,
    /// A full project path.
    pub project: Option<Arc<str>>,
}

#[derive(Debug, Clone, Default)]
pub struct Bucket {
    pub label: String,
    /// Cost per account; index = position in `Details::accounts`.
    pub per_account: Vec<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct Details {
    pub total: Totals,
    pub prev_cost: Option<f64>,
    pub buckets: Vec<Bucket>,
    pub busiest: Option<(String, u64)>,
    pub by_model: Vec<(String, Totals)>,
    pub by_account: Vec<(Owner, Totals)>,
    /// Full path (or the "other (N)" row), totals, distinct sessions.
    pub by_project: Vec<(Arc<str>, Totals, u32)>,
    /// Requests by weekday (Monday = 0) and local hour.
    pub heatmap: [[u32; 24]; 7],
    pub cache_saved: f64,
    /// The filter menu's accounts, in colour order; never narrowed by the filter.
    pub accounts: Vec<Owner>,
    /// The filter menu's projects; never narrowed by the filter.
    pub projects: Vec<Arc<str>>,
    pub data_since: Option<i64>,
}

pub fn build(
    recs: &[Rec],
    prices: &PriceBook,
    filter: &Filter,
    order: &[Owner],
    now: DateTime<Local>,
) -> Details {
    build_in(recs, prices, filter, order, now)
}

fn build_in<Tz: TimeZone>(
    recs: &[Rec],
    prices: &PriceBook,
    filter: &Filter,
    order: &[Owner],
    now: DateTime<Tz>,
) -> Details {
    let tz = now.timezone();
    let today = now.date_naive();
    let first = first_day(filter.range, today);
    let start = day_start(&tz, first);
    let end = day_start(&tz, today + Duration::days(1));
    // the previous period is as long as this one has run so far: today until now is
    // compared with yesterday until the same time
    let prev_start = day_start(&tz, first - Duration::days(filter.range.days()));
    let prev_end = prev_start + (now.timestamp() - start).max(0);
    let data_since = recs.iter().map(|r| r.t).min();
    let wants_prev = filter.range != Range::Days90 && data_since.is_some_and(|t| t <= prev_start);

    let (accounts, slots) = account_slots(recs, order);
    // `Some(None)`: the filtered account has no records at all, so nothing matches.
    let wanted_slot = filter.account.as_ref().map(|o| slots.get(o).copied());

    let hourly = filter.range == Range::Today;
    let n_buckets = if hourly {
        24
    } else {
        filter.range.days() as usize
    };
    let mut buckets: Vec<Bucket> = (0..n_buckets)
        .map(|i| Bucket {
            label: if hourly {
                format!("{i:02}:00")
            } else {
                day_label(first + Duration::days(i as i64))
            },
            per_account: vec![0.0; accounts.len()],
        })
        .collect();
    let mut bucket_requests = vec![0u64; n_buckets];

    let mut out = Details {
        data_since,
        ..Details::default()
    };
    let mut prev_cost = 0.0;
    let mut rates: HashMap<&str, Option<Rate>> = HashMap::new();
    let mut by_raw: HashMap<&str, Totals> = HashMap::new();
    let mut by_slot: HashMap<usize, Totals> = HashMap::new();
    let mut by_project: HashMap<Arc<str>, (Totals, HashSet<u64>)> = HashMap::new();

    for r in recs {
        if wanted_slot.is_some_and(|w| slots.get(&r.owner).copied() != w) {
            continue;
        }
        if filter.project.as_ref().is_some_and(|p| **p != *r.p) {
            continue;
        }
        let in_range = r.t >= start && r.t < end;
        let in_prev = wants_prev && r.t >= prev_start && r.t < prev_end.min(start);
        if !in_range && !in_prev {
            continue;
        }
        let rate = *rates.entry(&r.m).or_insert_with(|| prices.lookup(&r.m));
        // Incomplete streaming rows count tokens but cost nothing, as in `usage::summarize`.
        let cost = if r.inc {
            Some(0.0)
        } else {
            rate.map(|x| r.cost(x))
        };
        if in_prev {
            prev_cost += cost.unwrap_or(0.0);
            continue;
        }
        let Some(local) = tz.timestamp_opt(r.t, 0).earliest() else {
            continue;
        };
        let slot = slots.get(&r.owner).copied();
        out.total.add(r, cost);
        by_raw.entry(&r.m).or_default().add(r, cost);
        if let Some(slot) = slot {
            by_slot.entry(slot).or_default().add(r, cost);
        }
        let (t, sessions) = by_project.entry(r.p.clone()).or_default();
        t.add(r, cost);
        if r.sid != 0 {
            sessions.insert(r.sid);
        }
        if let Some(rate) = rate {
            out.cache_saved += r.cr as f64 * (rate.input - rate.cache_read);
        }
        out.heatmap[local.weekday().num_days_from_monday() as usize][local.hour() as usize] += 1;
        let idx = if hourly {
            Some(local.hour() as usize)
        } else {
            usize::try_from((local.date_naive() - first).num_days()).ok()
        };
        if let Some(i) = idx.filter(|&i| i < n_buckets) {
            bucket_requests[i] += 1;
            if let Some(slot) = slot {
                buckets[i].per_account[slot] += cost.unwrap_or(0.0);
            }
        }
    }

    out.prev_cost = wants_prev.then_some(prev_cost);
    let mut busiest: Option<(usize, u64)> = None;
    for (i, &n) in bucket_requests.iter().enumerate() {
        if n > 0 && busiest.is_none_or(|(_, best)| n > best) {
            busiest = Some((i, n));
        }
    }
    out.busiest = busiest.map(|(i, n)| (buckets[i].label.clone(), n));
    out.buckets = buckets;

    let mut by_model: HashMap<String, Totals> = HashMap::new();
    for (raw, t) in by_raw {
        by_model.entry(normalize_model(raw)).or_default().merge(&t);
    }
    out.by_model = by_model.into_iter().collect();
    out.by_model
        .sort_by(|a, b| by_cost(&a.1, &b.1).then(a.0.cmp(&b.0)));

    out.by_account = by_slot
        .into_iter()
        .map(|(i, t)| (accounts[i].clone(), t))
        .collect();
    out.by_account
        .sort_by(|a, b| by_cost(&a.1, &b.1).then(a.0.label().cmp(b.0.label())));

    out.by_project = project_rows(by_project);
    out.projects = project_menu(recs);
    out.accounts = accounts;
    out
}

fn by_cost(a: &Totals, b: &Totals) -> std::cmp::Ordering {
    b.cost
        .partial_cmp(&a.cost)
        .unwrap_or(std::cmp::Ordering::Equal)
        .then(b.tokens().cmp(&a.tokens()))
}

/// The filter menu's accounts in colour order, and each owner's slot. Built from every
/// record, so neither the range nor the filters move a colour.
fn account_slots(recs: &[Rec], order: &[Owner]) -> (Vec<Owner>, HashMap<Owner, usize>) {
    let present: HashSet<&Owner> = recs.iter().map(|r| &r.owner).collect();
    let mut list: Vec<Owner> = order
        .iter()
        .filter(|o| **o != Owner::Unknown && present.contains(o))
        .fold(Vec::new(), |mut v, o| {
            if !v.contains(o) {
                v.push(o.clone());
            }
            v
        });
    let mut rest: Vec<Owner> = Vec::new();
    for r in recs {
        if r.owner != Owner::Unknown && !list.contains(&r.owner) && !rest.contains(&r.owner) {
            rest.push(r.owner.clone());
        }
    }
    rest.sort_by(|a, b| a.label().cmp(b.label()));
    list.extend(rest);
    if present.contains(&Owner::Unknown) {
        list.push(Owner::Unknown);
    }
    let mut slots: HashMap<Owner, usize> = HashMap::new();
    if list.len() > MAX_ACCOUNTS {
        for (i, o) in list.iter().enumerate() {
            slots.insert(o.clone(), i.min(MAX_ACCOUNTS));
        }
        list.truncate(MAX_ACCOUNTS);
        list.push(Owner::Other);
        slots.insert(Owner::Other, MAX_ACCOUNTS);
    } else {
        for (i, o) in list.iter().enumerate() {
            slots.insert(o.clone(), i);
        }
    }
    (list, slots)
}

/// Every project in the data, by name; records without one are left out of the menu.
fn project_menu(recs: &[Rec]) -> Vec<Arc<str>> {
    let mut seen = HashSet::new();
    let mut v: Vec<Arc<str>> = recs
        .iter()
        .filter(|r| !r.p.is_empty() && seen.insert(r.p.clone()))
        .map(|r| r.p.clone())
        .collect();
    v.sort_by_cached_key(|p| (project_name(p).to_lowercase(), p.to_string()));
    v
}

/// Projects by cost; past four rows the tail folds into one "other (N)" row.
fn project_rows(groups: HashMap<Arc<str>, (Totals, HashSet<u64>)>) -> Vec<(Arc<str>, Totals, u32)> {
    let mut rows: Vec<(Arc<str>, Totals, HashSet<u64>)> =
        groups.into_iter().map(|(p, (t, s))| (p, t, s)).collect();
    rows.sort_by(|a, b| by_cost(&a.1, &b.1).then(a.0.cmp(&b.0)));
    if rows.len() > MAX_PROJECTS {
        let tail = rows.split_off(MAX_PROJECTS - 1);
        let n = tail.len();
        let mut totals = Totals::default();
        let mut sessions = HashSet::new();
        for (_, t, s) in tail {
            totals.merge(&t);
            sessions.extend(s);
        }
        let name: Arc<str> = lf!("other ({n})", "diğer ({n})").into();
        rows.push((name, totals, sessions));
    }
    rows.into_iter()
        .map(|(p, t, s)| (p, t, s.len() as u32))
        .collect()
}

/// "16 Kas" / "16 Nov": day and short month in the UI language, not the OS locale.
pub(crate) fn day_label(d: NaiveDate) -> String {
    const EN: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const TR: [&str; 12] = [
        "Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara",
    ];
    let m = d.month0() as usize;
    format!("{} {}", d.day(), l(EN[m], TR[m]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    const M: u64 = 1_000_000;

    fn tz() -> FixedOffset {
        FixedOffset::east_opt(3 * 3600).unwrap()
    }

    /// Wednesday 16 December 2026, 15:00 local.
    fn now() -> DateTime<FixedOffset> {
        tz().with_ymd_and_hms(2026, 12, 16, 15, 0, 0).unwrap()
    }

    fn at(day: u32, h: u32, min: u32) -> i64 {
        tz().with_ymd_and_hms(2026, 12, day, h, min, 0)
            .unwrap()
            .timestamp()
    }

    /// Noon `back` days before today.
    fn noon_back(back: i64) -> i64 {
        at(16, 12, 0) - back * 86_400
    }

    fn rec(t: i64, owner: Owner, input: u64) -> Rec {
        Rec {
            k: t as u64,
            t,
            m: "claude-opus-5-5".into(),
            i: input,
            cr: 0,
            cc: 0,
            c1: 0,
            o: 0,
            inc: false,
            p: "".into(),
            sid: 0,
            owner,
        }
    }

    fn acct(n: u32) -> Owner {
        Owner::Account(n, format!("a{n}@x.com").into())
    }

    fn filter(range: Range) -> Filter {
        Filter {
            range,
            account: None,
            project: None,
        }
    }

    fn run(recs: &[Rec], f: &Filter, order: &[Owner]) -> Details {
        build_in(recs, &PriceBook::default(), f, order, now())
    }

    #[test]
    fn ranges_and_buckets() {
        let recs = [rec(at(16, 10, 0), Owner::Unknown, M)];
        for (range, n) in [
            (Range::Today, 24),
            (Range::Days7, 7),
            (Range::Days30, 30),
            (Range::Days90, 90),
        ] {
            assert_eq!(run(&recs, &filter(range), &[]).buckets.len(), n);
        }
        let d = run(&recs, &filter(Range::Days7), &[]);
        assert_eq!(d.buckets[0].label, "10 Dec");
        assert_eq!(d.buckets[6].label, "16 Dec");
        let d = run(&recs, &filter(Range::Today), &[]);
        assert_eq!(d.buckets[14].label, "14:00");
        assert_eq!(d.buckets[10].per_account, vec![4.0]);
        assert_eq!(d.busiest, Some(("10:00".to_string(), 1)));
        assert_eq!(Range::Days7.start(now()), at(10, 0, 0));
        assert_eq!(Range::Today.start(now()), at(16, 0, 0));
    }

    #[test]
    fn previous_period_needs_enough_history() {
        let sixty: Vec<Rec> = (0..=60)
            .map(|i| rec(noon_back(i), Owner::Unknown, M))
            .collect();
        let d = run(&sixty, &filter(Range::Days30), &[]);
        // 30 days at $4 each, from day -59 to day -30
        assert!((d.prev_cost.unwrap() - 120.0).abs() < 1e-9);
        assert!((d.total.cost - 120.0).abs() < 1e-9);
        assert_eq!(run(&sixty, &filter(Range::Days90), &[]).prev_cost, None);
        let ten: Vec<Rec> = (0..=10)
            .map(|i| rec(noon_back(i), Owner::Unknown, M))
            .collect();
        assert_eq!(run(&ten, &filter(Range::Days30), &[]).prev_cost, None);
    }

    #[test]
    fn previous_period_ends_as_far_in_as_now() {
        // now is 15:00: yesterday until 15:00 counts, yesterday evening doesn't
        let recs = [
            rec(at(15, 10, 0), Owner::Unknown, M),
            rec(at(15, 20, 0), Owner::Unknown, M),
            rec(noon_back(2), Owner::Unknown, M),
            rec(at(16, 9, 0), Owner::Unknown, M),
        ];
        let d = run(&recs, &filter(Range::Today), &[]);
        assert!((d.prev_cost.unwrap() - 4.0).abs() < 1e-9);
        assert!((d.total.cost - 4.0).abs() < 1e-9);
        // 7 days: the previous week up to the same hour of its last day
        let recs = [
            rec(at(9, 14, 0), Owner::Unknown, M),
            rec(at(9, 16, 0), Owner::Unknown, M),
            rec(at(3, 0, 30), Owner::Unknown, M),
            rec(at(2, 12, 0), Owner::Unknown, M),
        ];
        let d = run(&recs, &filter(Range::Days7), &[]);
        assert!((d.prev_cost.unwrap() - 8.0).abs() < 1e-9);
    }

    #[test]
    fn average_counts_calendar_days_with_data() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let back = |n| Some(today - Duration::days(n));
        // data since three days ago at 23:00 still means four days
        assert_eq!(average_days(Range::Days7, today, back(3)), 4);
        assert_eq!(average_days(Range::Days7, today, back(100)), 7);
        assert_eq!(average_days(Range::Days30, today, None), 30);
        assert_eq!(average_days(Range::Days90, today, back(0)), 1);
        assert_eq!(
            average_days(Range::Days7, today, Some(today + Duration::days(1))),
            1
        );
    }

    #[test]
    fn colours_follow_account_order_not_cost() {
        let (a, b) = (acct(1), acct(2));
        let recs = [
            rec(noon_back(3), a.clone(), M),
            rec(at(16, 9, 0), b.clone(), 5 * M),
            rec(at(16, 9, 5), b.clone(), 5 * M),
        ];
        let order = [a.clone(), b.clone()];
        let d = run(&recs, &filter(Range::Days30), &order);
        assert_eq!(d.accounts, vec![a.clone(), b.clone()]);
        let d = run(&recs, &filter(Range::Today), &order);
        assert_eq!(d.accounts, vec![a.clone(), b.clone()]);
        assert_eq!(d.buckets[9].per_account, vec![0.0, 40.0]);

        let many: Vec<Owner> = (1..=10).map(acct).collect();
        let recs: Vec<Rec> = many
            .iter()
            .map(|o| rec(at(16, 10, 0), o.clone(), M))
            .collect();
        let d = run(&recs, &filter(Range::Today), &many);
        assert_eq!(d.accounts.len(), 9);
        assert_eq!(d.accounts[8], Owner::Other);
        assert_eq!(d.buckets[10].per_account.len(), 9);
        assert_eq!(d.buckets[10].per_account[8], 8.0);
        let other = d.by_account.iter().find(|(o, _)| *o == Owner::Other);
        assert_eq!(other.unwrap().1.requests, 2);
    }

    #[test]
    fn accounts_not_in_order_follow_sorted_with_unknown_last() {
        let recs = [
            rec(at(16, 1, 0), Owner::Unknown, M),
            rec(at(16, 2, 0), Owner::Email("z@x.com".into()), M),
            rec(at(16, 3, 0), Owner::Email("m@x.com".into()), M),
            rec(at(16, 4, 0), acct(2), M),
        ];
        let d = run(&recs, &filter(Range::Today), &[acct(2), acct(1)]);
        assert_eq!(
            d.accounts,
            vec![
                acct(2),
                Owner::Email("m@x.com".into()),
                Owner::Email("z@x.com".into()),
                Owner::Unknown
            ]
        );
    }

    #[test]
    fn heatmap_counts_weekday_and_hour() {
        // Monday 14 December 2026, 09:30 local
        let recs = [rec(at(14, 9, 30), Owner::Unknown, M)];
        let d = run(&recs, &filter(Range::Days7), &[]);
        assert_eq!(d.heatmap[0][9], 1);
        assert_eq!(d.heatmap.iter().flatten().sum::<u32>(), 1);
    }

    #[test]
    fn projects_group_sessions_and_fold_tail() {
        let mut recs = Vec::new();
        // project n costs n dollars-ish; p1 has two sessions and an unsessioned row
        for (n, path) in ["/w/p1", "/w/p2", "/w/p3", "/w/p4", "/w/p5"]
            .iter()
            .enumerate()
        {
            let mut r = rec(at(16, 8 + n as u32, 0), Owner::Unknown, (n as u64 + 1) * M);
            r.p = (*path).into();
            r.sid = n as u64 + 100;
            recs.push(r);
        }
        let mut extra = rec(at(16, 7, 0), Owner::Unknown, M);
        extra.p = "/w/p5".into();
        extra.sid = 7;
        recs.push(extra);
        let mut nosid = rec(at(16, 7, 30), Owner::Unknown, M);
        nosid.p = "/w/p5".into();
        recs.push(nosid);
        let d = run(&recs, &filter(Range::Today), &[]);
        assert_eq!(d.by_project.len(), 4);
        assert_eq!(&*d.by_project[0].0, "/w/p5");
        assert_eq!(d.by_project[0].2, 2);
        assert_eq!(d.by_project[0].1.requests, 3);
        assert_eq!(&*d.by_project[1].0, "/w/p4");
        assert_eq!(&*d.by_project[2].0, "/w/p3");
        assert_eq!(&*d.by_project[3].0, "other (2)");
        assert_eq!(d.by_project[3].1.requests, 2);
        assert_eq!(d.by_project[3].2, 2);
        assert_eq!(d.projects.len(), 5);

        // four projects or fewer: all shown
        let d = run(&recs[..4], &filter(Range::Today), &[]);
        assert_eq!(d.by_project.len(), 4);
        assert!(d.by_project.iter().all(|(p, ..)| p.starts_with("/w/")));
    }

    #[test]
    fn cache_saved_uses_rate_difference() {
        let mut r = rec(at(16, 10, 0), Owner::Unknown, 0);
        r.cr = M;
        let d = run(&[r], &filter(Range::Today), &[]);
        assert!((d.cache_saved - 3.8).abs() < 1e-9);
    }

    #[test]
    fn account_filter_narrows_everything_but_menus() {
        let (a, b) = (acct(1), acct(2));
        let mut ra = rec(at(16, 9, 0), a.clone(), M);
        ra.p = "/w/one".into();
        let mut rb = rec(at(16, 10, 0), b.clone(), 2 * M);
        rb.p = "/w/two".into();
        let old = rec(noon_back(40), b.clone(), M);
        let recs = [ra, rb, old];
        let f = Filter {
            range: Range::Today,
            account: Some(a.clone()),
            project: None,
        };
        let d = run(&recs, &f, &[a.clone(), b.clone()]);
        assert_eq!(d.total.requests, 1);
        assert!((d.total.cost - 4.0).abs() < 1e-9);
        assert_eq!(d.by_account.len(), 1);
        assert_eq!(d.by_project.len(), 1);
        assert_eq!(d.buckets[10].per_account, vec![0.0, 0.0]);
        assert_eq!(d.heatmap.iter().flatten().sum::<u32>(), 1);
        assert_eq!(d.accounts, vec![a.clone(), b.clone()]);
        assert_eq!(d.projects.len(), 2);
        assert_eq!(d.data_since, Some(noon_back(40)));

        let f = Filter {
            range: Range::Today,
            account: None,
            project: Some("/w/two".into()),
        };
        let d = run(&recs, &f, &[a, b]);
        assert_eq!(d.total.requests, 1);
        assert_eq!(d.accounts.len(), 2);
    }
}
