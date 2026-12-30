//! What a claim run was asked to do: the arguments of `lootnap claim`.

use serde_json::{Value, json};

use crate::upstream::{UPSTREAM, epic_product_key, store_host};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Trigger {
    /// By the tray's schedule: no window is shown.
    Scheduled,
    /// The user asked for it, so a claim's window is shown.
    ClaimNow,
    DryRun,
    /// By the tray, only to ask the stores whether the user is still signed in. It claims nothing, and the tray ends it whenever
    /// something else is to start.
    SignIns,
}

impl Trigger {
    /// Its name in the log.
    pub fn name(self) -> &'static str {
        match self {
            Trigger::Scheduled => "scheduled",
            Trigger::ClaimNow => "claim now",
            Trigger::DryRun => "dry run",
            Trigger::SignIns => "sign-ins",
        }
    }

    /// Whether it may open that page of upstream's. Fab's claims need no script that could stop before the order: the background
    /// itself has its page add an asset or accept Fab's licence agreement.
    pub fn may_open(self, address: &str) -> bool {
        match self {
            Trigger::Scheduled | Trigger::ClaimNow => true,
            Trigger::DryRun => epic_product_key(address).is_some(),
            Trigger::SignIns => false,
        }
    }

    /// What upstream's popup would ask the background for at the start; a scheduled run's alarms ask by themselves.
    pub fn first_message(self, has_product: bool) -> Option<Value> {
        // A dry run is Epic's alone: no other store's script has a mode that stops before the claim.
        let action = match self {
            Trigger::Scheduled => return None,
            Trigger::ClaimNow if !has_product => "claim",
            Trigger::ClaimNow | Trigger::DryRun => "retryEpicClaim",
            // It asks those that are not recorded as signed in, as in the extension when its popup opens.
            Trigger::SignIns => "recheckLogins",
        };
        Some(json!({ "target": "background", "action": action }))
    }
}

#[derive(Debug, PartialEq)]
pub struct ClaimOptions {
    pub trigger: Trigger,
    /// The one product to claim ("p/<slug>"); none: every listed free game.
    pub product: Option<String>,
    /// What the main window's button would send upstream's background, in place of "claim".
    pub message: Option<Value>,
    /// Of `Trigger::SignIns`: the stores to ask, by id. Empty: all without a fresh proof.
    pub stores: Vec<String>,
}

impl ClaimOptions {
    /// Not a check of the stores.
    pub fn is_for_one_game(&self) -> bool {
        self.product.is_some() || self.message.as_ref().is_some_and(|message| message["action"] == "claimListedGame")
    }
}

pub fn parse_args(args: &[String]) -> Result<ClaimOptions, String> {
    let mut options = ClaimOptions { trigger: Trigger::ClaimNow, product: None, message: None, stores: Vec::new() };
    match args {
        [only] if only == "--epic" => {
            options.message = Some(json!({ "target": "background", "action": "retryEpicClaim" }));
            return Ok(options);
        }
        [sign_ins, stores @ ..] if sign_ins == "--sign-ins" && stores.iter().all(|id| UPSTREAM.stores.iter().any(|store| store.id == *id)) => {
            return Ok(ClaimOptions { trigger: Trigger::SignIns, stores: stores.to_vec(), ..options });
        }
        // Upstream claims it only if it is in that store's list.
        [listed, platform, link] if listed == "--listed" => {
            store_host(link).ok_or_else(|| format!("not a store's page: {link}"))?;
            let data = json!({ "platform": platform, "link": link });
            options.message = Some(json!({ "target": "background", "action": "claimListedGame", "data": data }));
            return Ok(options);
        }
        _ => {}
    }
    for arg in args {
        match arg.as_str() {
            "--dry-run" if options.trigger == Trigger::ClaimNow => options.trigger = Trigger::DryRun,
            "--scheduled" if options.trigger == Trigger::ClaimNow => options.trigger = Trigger::Scheduled,
            address if options.product.is_none() && !address.starts_with('-') => {
                let product = epic_product_key(address).ok_or_else(|| format!("not an Epic Games Store product page: {address}"))?;
                options.product = Some(product);
            }
            _ => return Err(format!("unexpected argument: {arg}")),
        }
    }
    if options.trigger == Trigger::Scheduled && options.product.is_some() {
        return Err("--scheduled takes no address".into());
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<ClaimOptions, String> {
        parse_args(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn claim_arguments_are_read() {
        assert_eq!(parse(&[]).unwrap(), ClaimOptions { trigger: Trigger::ClaimNow, product: None, message: None, stores: Vec::new() });
        assert_eq!(parse(&["--epic"]).unwrap().message.unwrap()["action"], "retryEpicClaim");
        let listed = parse(&["--listed", "Steam", "https://store.steampowered.com/app/1/A/"]).unwrap();
        assert_eq!((listed.trigger, &listed.message.unwrap()["data"]["platform"]), (Trigger::ClaimNow, &json!("Steam")));
        assert_eq!(parse(&["--scheduled"]).unwrap().trigger, Trigger::Scheduled);
        let options = parse(&["--dry-run", "https://store.epicgames.com/en-US/p/some-game"]).unwrap();
        assert_eq!(options, ClaimOptions { trigger: Trigger::DryRun, product: Some("p/some-game".into()), message: None, stores: Vec::new() });
        for args in [
            &["--nope"][..],
            &["--listed", "Steam", "https://evil.example/app/1"],
            &["--epic", "--scheduled"],
            &["--sign-ins", "nowhere"],
            &["--sign-ins", "--scheduled"],
            &["--sign-ins", "https://store.epicgames.com/p/a"],
            &["https://example.com/p/x"],
            &["--dry-run", "--scheduled"],
            &["--scheduled", "https://store.epicgames.com/p/a"],
            &["https://store.epicgames.com/p/a", "https://store.epicgames.com/p/b"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn a_run_for_one_game_is_told_from_a_check() {
        let is_for_one = |args: &[&str]| parse(args).unwrap().is_for_one_game();
        let page = "https://store.epicgames.com/en-US/p/some-game";
        assert!(is_for_one(&[page]) && is_for_one(&["--dry-run", page]));
        assert!(is_for_one(&["--listed", "Steam", "https://store.steampowered.com/app/1/A/"]));
        for args in [&[][..], &["--scheduled"], &["--dry-run"], &["--epic"]] {
            assert!(!is_for_one(args), "{args:?}");
        }
    }

    #[test]
    fn a_dry_run_opens_only_the_pages_whose_script_stops_before_the_order() {
        assert!(Trigger::DryRun.may_open("https://store.epicgames.com/en-US/p/a?lang=en-US"));
        for address in ["https://www.fab.com/limited-time-free", "https://store.steampowered.com/app/1/A/", "https://www.gog.com/"] {
            assert!(!Trigger::DryRun.may_open(address), "{address}");
            assert!(Trigger::Scheduled.may_open(address) && Trigger::ClaimNow.may_open(address), "{address}");
        }
    }

    #[test]
    fn a_look_at_the_sign_ins_claims_nothing() {
        let options = parse(&["--sign-ins"]).unwrap();
        assert_eq!(options, ClaimOptions { trigger: Trigger::SignIns, product: None, message: None, stores: Vec::new() });
        assert_eq!(parse(&["--sign-ins", "epic", "gog"]).unwrap(), ClaimOptions { stores: vec!["epic".into(), "gog".into()], ..parse(&["--sign-ins"]).unwrap() });
        assert_eq!(options.trigger.first_message(false).unwrap()["action"], "recheckLogins");
        for address in ["https://store.epicgames.com/en-US/p/a", "https://www.fab.com/limited-time-free", "https://www.gog.com/"] {
            assert!(!options.trigger.may_open(address), "{address}");
        }
    }

    #[test]
    fn a_run_asks_upstream_for_what_its_trigger_means() {
        let action = |trigger: Trigger, has_product| trigger.first_message(has_product).map(|message| message["action"].clone());
        assert_eq!(action(Trigger::ClaimNow, false), Some(json!("claim")));
        // Epic's list is read first, then the one game is asked for.
        assert_eq!(action(Trigger::ClaimNow, true), Some(json!("retryEpicClaim")));
        for has_product in [false, true] {
            assert_eq!(action(Trigger::DryRun, has_product), Some(json!("retryEpicClaim")), "only Epic's script can stop before the order");
            assert_eq!(action(Trigger::Scheduled, has_product), None);
        }
    }
}
