//! The readability guard of Mixdog's `theme-file.ts` (`resolveTheme`): a theme's colours for one mode, then every ink,
//! on every surface it is drawn on as the stylesheets compose it under the theme, nudged to 4.5:1 (with a margin) and
//! reported. Ported step for step: the same order of fitting, the same passes and the same arithmetic, so the fitted
//! inks and derived tokens are the reference's own.

use std::collections::HashMap;

use super::json::js_number;
use super::surfaces::{self, Backdrop, INKS, Ink, Target, WASHES, Wash};
use super::{Adjustment, BUILTIN_ROLES, ROLE_FALLBACK, ResolvedTheme, Role, ThemeFile};
use crate::color::{Hex, TEXT_CONTRAST, contrast_ratio, fit_ink};
use crate::tokens::{self, Mode};

/// The guard's target over 4.5:1: the browser composites a mixed plate in 8 bits and dithers a gradient wash, which
/// together move a channel by up to two steps from the exact mix; on the darkest plates a step is 1% of the contrast.
fn guard_contrast() -> f64 {
    TEXT_CONTRAST * 1.02
}

/// Body text keeps at least this many times muted text's contrast on the canvas, so muted stays visibly the quieter
/// of the two once the guard has had to lift it to its floor.
const HIERARCHY: f64 = 1.25;

/// The least share of its ink, in percent, a wash tinted with that ink keeps: below it the status cue is gone.
const TINT_FLOOR: f64 = 10.0;

/// The colours, the roles the theme decides and the derived tokens, as the guard changes them.
struct State {
    mode: Mode,
    colors: [Hex; Role::COUNT],
    supplied: Vec<Role>,
    derived: Vec<(String, String)>,
}

impl State {
    fn color(&self, role: Role) -> Hex {
        self.colors[role.index()]
    }

    fn set(&mut self, role: Role, color: Hex) {
        self.colors[role.index()] = color;
        if !self.supplied.contains(&role) {
            self.supplied.push(role);
        }
    }

    /// A derived token set as a JavaScript object property is: a new one goes last, an old one keeps its place.
    fn derive(&mut self, token: &str, value: String) {
        match self.derived.iter_mut().find(|(name, _)| name == token) {
            Some(entry) => entry.1 = value,
            None => self.derived.push((token.to_owned(), value)),
        }
    }

    /// The token declarations the theme paints, as one map (a later declaration of a token wins).
    fn painted(&self) -> HashMap<String, String> {
        tokens::painted_tokens(&self.colors, &self.supplied, &self.derived).into_iter().map(|token| (token.name, token.value)).collect()
    }

    fn fit_into(&mut self, ink: &Ink, color: Hex) {
        match ink.target {
            Target::Role(role) => self.set(role, color),
            Target::Token(token) => self.derive(token, color.to_string()),
        }
    }
}

fn reads(ink: Hex, backdrops: &[Backdrop]) -> bool {
    backdrops.iter().all(|backdrop| surfaces::drawn_contrast(ink, backdrop) >= guard_contrast())
}

/// An opaque ink fitted to read on every backdrop as drawn: a veiled plate dims its ink with it, so the target is
/// raised until the veiled reading holds as well.
fn fit(ink: Hex, backdrops: &[Backdrop]) -> Hex {
    let mut fitted = ink.opaque();
    let colors: Vec<Hex> = backdrops.iter().map(|backdrop| backdrop.color).collect();
    let mut target = guard_contrast();
    while target <= 21.0 && !reads(fitted, backdrops) {
        fitted = fit_ink(ink.opaque(), &colors, target);
        // No lightness reached this target, so none reaches a higher one: fit_ink gives this same fallback for every
        // target left.
        if colors.iter().any(|&color| contrast_ratio(fitted, color) < target) {
            break;
        }
        target += 0.05;
    }
    fitted
}

/// How far apart two colours are, in sRGB steps (JavaScript's `Math.hypot`, to the last bit).
fn distance(a: Hex, b: Hex) -> f64 {
    let deltas = [0, 1, 2].map(|at| f64::from(a.rgb[at]) - f64::from(b.rgb[at]));
    let max = deltas.iter().fold(0.0_f64, |max, delta| max.max(delta.abs()));
    if max == 0.0 {
        return 0.0;
    }
    // V8 normalises to the largest value and sums with Kahan compensation.
    let mut sum = 0.0_f64;
    let mut compensation = 0.0_f64;
    for delta in deltas {
        let n = delta.abs() / max;
        let summand = n * n - compensation;
        let preliminary = sum + summand;
        compensation = (preliminary - sum) - summand;
        sum = preliminary;
    }
    sum.sqrt() * max
}

fn adjusted(adjustments: &mut Vec<Adjustment>, subject: &'static str, from: Hex, to: Hex, against: Vec<&'static str>) {
    match adjustments.iter_mut().find(|entry| entry.subject == subject) {
        Some(earlier) => {
            earlier.to = to;
            earlier.against = against;
        }
        None => adjustments.push(Adjustment { subject, from, to, against }),
    }
}

fn ids(backdrops: &[Backdrop]) -> Vec<&'static str> {
    backdrops.iter().map(|backdrop| backdrop.id).collect()
}

fn washed(id: &str) -> bool {
    WASHES.iter().any(|wash| wash.surfaces.contains(&id))
}

fn ink_role(ink: &Ink) -> Role {
    match ink.target {
        Target::Role(role) => role,
        Target::Token(token) => panic!("theme-file: the ink of a wash is a role, not {token}"),
    }
}

pub(super) fn resolve(theme: &ThemeFile, app_mode: Mode) -> ResolvedTheme {
    let mode = theme.appearance.unwrap_or(app_mode);
    let mut state = State { mode, colors: BUILTIN_ROLES[mode.index()], supplied: Vec::new(), derived: Vec::new() };
    for role in Role::ALL {
        if let Some(own) = theme.colors(role).get(mode) {
            state.set(role, own);
        }
    }
    for (role, sibling) in ROLE_FALLBACK {
        if state.supplied.contains(&role) || !state.supplied.contains(&sibling) {
            continue;
        }
        let color = state.color(sibling);
        state.set(role, color);
    }
    let published = state.colors;
    let mut adjustments = Vec::new();
    guard_inks(&mut state, &mut adjustments);
    // Muted text kept quieter than body text: when muted has risen to its floor, body text is lifted away from the
    // canvas until it holds HIERARCHY times muted's contrast there (muted is never lowered below its floor), and the
    // inks read on surfaces mixed from the text are guarded again. Only a palette that ranks them so is held to it.
    let background = published[Role::Background.index()];
    let ranked = contrast_ratio(surfaces::flatten(published[Role::TextMuted.index()], background), background)
        < contrast_ratio(surfaces::flatten(published[Role::Text.index()], background), background);
    let mut round = 0;
    while round < 3 && lift_text(&mut state, &mut adjustments, ranked) {
        guard_inks(&mut state, &mut adjustments);
        round += 1;
    }
    thin_washes(&mut state, &mut adjustments, &published);
    ResolvedTheme { mode, colors: state.colors, supplied: state.supplied, derived: state.derived, adjustments }
}

/// Every ink fitted against the plates it is read on (the washes tinted with it apart, which `thin_washes` weighs).
fn guard_inks(state: &mut State, adjustments: &mut Vec<Adjustment>) {
    for ink in &INKS {
        let read = |state: &State| {
            let painted = state.painted();
            let color = surfaces::ink_color(ink, &painted, state.mode);
            let mut backdrops = surfaces::ink_backdrops(ink, &painted, state.mode);
            backdrops.retain(|backdrop| !washed(backdrop.id));
            (color, backdrops)
        };
        let (mut color, mut backdrops) = read(state);
        // Unset, reply-bold is the ink it sits in (currentColor), guarded as that ink.
        let Some(from) = color else { continue };
        if reads(from, &backdrops) {
            continue;
        }
        // A surface mixed from the ink itself (the user bubble takes 5% of the text) moves as the ink is fitted, so the
        // fit is repeated against the moved surface until it holds.
        let mut pass = 0;
        while let Some(current) = color
            && pass < 3
            && !reads(current, &backdrops)
        {
            let fitted = fit(current, &backdrops);
            state.fit_into(ink, fitted);
            (color, backdrops) = read(state);
            pass += 1;
        }
        let Some(to) = color else { continue };
        adjusted(adjustments, ink.id, from, to, ids(&backdrops));
    }
}

fn lift_text(state: &mut State, adjustments: &mut Vec<Adjustment>, ranked: bool) -> bool {
    let painted = state.painted();
    let canvas = Backdrop { id: "canvas", color: surfaces::canvas_color(&painted, state.mode), veil: None };
    let ink = |id: &str| surfaces::ink_color(surfaces::ink_named(id), &painted, state.mode).unwrap_or_else(|| panic!("theme-file: {id} has a colour"));
    let text = ink("text");
    let needed = HIERARCHY * surfaces::drawn_contrast(ink("text-muted"), &canvas);
    if !ranked || surfaces::drawn_contrast(text, &canvas) >= needed {
        return false;
    }
    let lifted = fit_ink(text.opaque(), &[canvas.color], needed);
    if lifted == text {
        return false;
    }
    state.set(Role::Text, lifted);
    adjusted(adjustments, "text", text, lifted, vec!["canvas"]);
    true
}

/// A wash tinted with its own ink (a warning notice's card, a changed-line count's chip, a destructive button) cannot
/// be read by fitting that ink against it alone: a brighter ink tints a brighter wash. The wash is held at a share of
/// its tint while the ink is fitted against it, and the share kept is the one whose larger change (the ink's or a
/// wash's, in sRGB steps) is smallest: at share 0 a wash is the plate the ink was already fitted on, so a share holds.
fn thin_washes(state: &mut State, adjustments: &mut Vec<Adjustment>, published: &[Hex; Role::COUNT]) {
    let mut inks: Vec<&str> = Vec::new();
    for wash in &WASHES {
        if !inks.contains(&wash.ink) {
            inks.push(wash.ink);
        }
    }
    for ink_id in inks {
        let ink = surfaces::ink_named(ink_id);
        let role = ink_role(ink);
        let washes: Vec<&Wash> = WASHES.iter().filter(|wash| wash.ink == ink_id).collect();
        let backdrops = |state: &State| surfaces::ink_backdrops(ink, &state.painted(), state.mode);
        let on = |state: &State, ids: &[&str]| -> Vec<Backdrop> { backdrops(state).into_iter().filter(|backdrop| ids.contains(&backdrop.id)).collect() };
        let Some(current) = surfaces::ink_color(ink, &state.painted(), state.mode) else { continue };
        let short: Vec<&Wash> = washes.iter().copied().filter(|wash| !reads(current, &on(state, wash.surfaces))).collect();
        if short.is_empty() {
            continue;
        }
        let canvas = surfaces::canvas_color(&state.painted(), state.mode);
        let others: Vec<Backdrop> = backdrops(state).into_iter().filter(|backdrop| !washed(backdrop.id)).collect();
        let original: HashMap<&str, Hex> = backdrops(state).into_iter().map(|backdrop| (backdrop.id, backdrop.color)).collect();
        let short_surfaces: Vec<&'static str> = short.iter().flat_map(|wash| wash.surfaces.iter().copied()).collect();
        let hold = |state: &mut State, share: f64| {
            for wash in &washes {
                let kept = if short.contains(wash) { share } else { 100.0 };
                let value = if wash.under_background {
                    format!("color-mix(in srgb, {} {}%, {})", original[wash.surfaces[0]], js_number(kept), state.color(Role::Background))
                } else {
                    format!("color-mix(in srgb, {current} {}%, transparent)", js_number((wash.weight * kept) / 100.0))
                };
                state.derive(&format!("--mx-{}", wash.name), value);
            }
        };
        let all = |state: &State| -> Vec<Backdrop> { others.iter().copied().chain(on(state, &short_surfaces)).collect() };
        let (mut best_share, mut best_fitted, mut best_cost) = (100.0, current, f64::INFINITY);
        for share in (0..=100_u8).rev().step_by(5) {
            let share = f64::from(share);
            hold(state, share);
            let plates_now = all(state);
            let fitted = if reads(current, &plates_now) { current } else { fit(current, &plates_now) };
            let plates: HashMap<&str, Hex> = backdrops(state).into_iter().map(|backdrop| (backdrop.id, backdrop.color)).collect();
            let cost = short_surfaces
                .iter()
                .map(|id| distance(original[id], plates[id]))
                .fold(distance(surfaces::flatten(current, canvas), surfaces::flatten(fitted, canvas)), f64::max);
            if cost < best_cost {
                (best_share, best_fitted, best_cost) = (share, fitted, cost);
            }
        }
        hold(state, best_share);
        // A wash is never thinned past its cue: one left with less than TINT_FLOOR% of its ink instead keeps TINT_FLOOR%
        // of the ink as published, over its plate moved away from the ink (darkened under a light ink, lightened under a
        // dark one) by the least, in 5% steps, at which the fitted ink reads there. Where no shade does (a black canvas
        // cannot darken), the shade needing the smallest further move of the ink is kept and the ink fitted on it.
        let faded: Vec<&Wash> = short.iter().copied().filter(|wash| (wash.weight * best_share) / 100.0 < TINT_FLOOR).collect();
        if !faded.is_empty() {
            let tint = surfaces::flatten(published[role.index()], state.color(Role::Background));
            let away = if contrast_ratio(best_fitted, Hex::BLACK) > contrast_ratio(best_fitted, Hex::WHITE) { "0 0 0" } else { "255 255 255" };
            let floor = js_number(TINT_FLOOR);
            let paint = |state: &mut State, shade: u8| {
                for wash in &faded {
                    let value = if wash.under_background {
                        format!("color-mix(in srgb, {tint} {floor}%, color-mix(in srgb, {} {}%, rgb({away})))", state.color(Role::Background), 100 - shade)
                    } else {
                        format!("color-mix(in srgb, {tint} {floor}%, rgb({away} / {shade}%))")
                    };
                    state.derive(&format!("--mx-{}", wash.name), value);
                }
            };
            let (mut chosen_shade, mut chosen_fitted, mut chosen_cost) = (0, best_fitted, f64::INFINITY);
            let mut shade = 0;
            while shade <= 100 && chosen_cost > 0.0 {
                paint(state, shade);
                let plates_now = all(state);
                let fitted = if reads(best_fitted, &plates_now) { best_fitted } else { fit(best_fitted, &plates_now) };
                let cost = distance(surfaces::flatten(best_fitted, canvas), surfaces::flatten(fitted, canvas));
                if cost < chosen_cost {
                    (chosen_shade, chosen_fitted, chosen_cost) = (shade, fitted, cost);
                }
                shade += 5;
            }
            paint(state, chosen_shade);
            best_fitted = chosen_fitted;
        }
        if best_fitted != current {
            state.set(role, best_fitted);
            let against = ids(&others).into_iter().chain(short_surfaces.iter().copied()).collect();
            adjusted(adjustments, ink.id, current, best_fitted, against);
        }
        if best_share < 100.0 {
            for wash in &short {
                let first = wash.surfaces[0];
                let now = on(state, &[first]).first().map_or(original[first], |backdrop| backdrop.color);
                adjusted(adjustments, wash.name, original[first], now, wash.surfaces.to_vec());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_is_v8_hypot() {
        assert_eq!(distance(Hex::new(0, 0, 0), Hex::new(2, 3, 6)), 7.0);
        assert_eq!(distance(Hex::new(9, 9, 9), Hex::new(9, 9, 9)), 0.0);
        assert_eq!(distance(Hex::new(0, 0, 0), Hex::new(17, 33, 91)).to_bits(), 98.28021163998378_f64.to_bits());
    }

    #[test]
    fn the_guard_margin_is_two_percent_over_aa() {
        assert_eq!(guard_contrast(), 4.5 * 1.02);
    }
}
