//! Where one block connection's input lease stands, and its taking over
//! of an owner-only block (handoff D102, D115, D153; gui-design D64).
//!
//! No I/O: [`Lease`] takes what the window and the server say and answers
//! with the requests to send, through a `send` that sends one and returns
//! its request id. A lease follows the focus (D102); on a block whose
//! input is its owner's (C77) it is asked for only after the user
//! confirmed taking it over and the owner granted it (D153).

use rusty_term::gui::source::{Refusal, Take};

/// A request the lease needs sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// `AcquireLease`.
    Acquire,
    /// `ReleaseLease`.
    Release,
    /// `RequestLease`: ask the owner for a grant.
    Request,
}

/// What the user said about taking an owner-only block over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Consent {
    /// Nothing, or they cancelled: a grant is not used.
    #[default]
    None,
    /// Confirmed, waiting for the owner's grant.
    Asking,
    /// Confirmed and granted: the lease follows the focus.
    Taking,
    /// Gave the input back; the grant may still be live.
    GivenBack,
}

/// One block connection's lease.
#[derive(Debug, Default)]
pub struct Lease {
    /// The block has the focus, so its lease is wanted.
    pub wanted: bool,
    /// The server gave this client the lease and hasn't taken it back.
    pub held: bool,
    /// How many times a held lease was lost, counted where it is lost so
    /// a loss and a regain between two looks is still seen.
    pub lost: u64,
    /// The pending `AcquireLease`.
    asking: Option<u64>,
    /// The pending `RequestLease`.
    requesting: Option<u64>,
    /// Its input is its owner's: learned from a refusal or a grant.
    gated: bool,
    /// This client holds a live grant on it.
    grant: bool,
    consent: Consent,
    refused: Option<Refusal>,
    /// The grant ended while it was in use.
    ended: bool,
    /// The place the window last gave the block.
    pub place: Option<(u16, u16)>,
    /// The size last asked for.
    pub sizing: Option<(u16, u16)>,
}

impl Lease {
    fn drop_hold(&mut self) {
        self.lost += u64::from(self.held);
        self.held = false;
    }

    /// The block's connection ended: nothing is held or pending on it.
    /// What is wanted stays, and [`Lease::revived`] asks again.
    pub fn disconnected(&mut self) {
        self.drop_hold();
        self.asking = None;
        self.requesting = None;
        self.sizing = None;
    }

    /// A lease for a block placed at `place`.
    pub fn at(place: (u16, u16)) -> Self {
        Self {
            place: Some(place),
            ..Self::default()
        }
    }

    /// What the window should show of taking the block over.
    pub fn take(&self) -> Take {
        if self.held && self.gated {
            return Take::Held;
        }
        // Confirmed, not yet held: asking until the lease is held, even
        // on a grant waiting for the focus (gui-design D64 3).
        if matches!(self.consent, Consent::Asking | Consent::Taking) {
            return Take::Asking;
        }
        if let Some(refused) = self.refused {
            return Take::Refused(refused);
        }
        match self.ended {
            true => Take::Ended,
            false => Take::Rest,
        }
    }

    /// Whether the lease may be asked for without the user: always on an
    /// open block, and on an owner-only one only while taking it over.
    fn may_ask(&self) -> bool {
        !self.gated || (self.grant && self.consent == Consent::Taking)
    }

    /// The focus came (`wanted`) or went: ask for the lease, or give it
    /// back.
    pub fn want(&mut self, wanted: bool, send: &mut dyn FnMut(Ask) -> u64) {
        self.wanted = wanted;
        self.settle(send);
    }

    /// Ask for the lease when wanted, allowed, and neither held nor asked
    /// for; give it back when not wanted.
    fn settle(&mut self, send: &mut dyn FnMut(Ask) -> u64) {
        if self.wanted && !self.held && self.asking.is_none() && self.may_ask() {
            self.asking = Some(send(Ask::Acquire));
        } else if !self.wanted && self.held {
            send(Ask::Release);
            self.drop_hold();
        }
    }

    /// The answer to request `req`: done, or refused for `reason`. A
    /// refused request that isn't the lease's means input after the lease
    /// was lost.
    pub fn answered(&mut self, req: u64, refused: Option<&str>, send: &mut dyn FnMut(Ask) -> u64) {
        if self.asking == Some(req) {
            self.asking = None;
            return self.acquired(refused, send);
        }
        if self.requesting == Some(req) {
            self.requesting = None;
            return self.requested(refused, send);
        }
        if refused.is_some() {
            self.drop_hold();
        }
    }

    fn acquired(&mut self, refused: Option<&str>, send: &mut dyn FnMut(Ask) -> u64) {
        let Some(reason) = refused else {
            match self.wanted && self.may_ask() {
                true => self.held = true,
                // The focus moved on, or the ask was cancelled: given back.
                false => {
                    send(Ask::Release);
                }
            }
            return;
        };
        if !reason.starts_with("input_gated") {
            // Someone else holds it: shown as its holder (D64 4).
            if self.consent == Consent::Taking {
                self.consent = Consent::None;
            }
            return;
        }
        self.gated = true;
        self.grant = false;
        // Taking over on a grant that had ended: ask the owner (D153 3).
        if self.consent == Consent::Taking {
            self.consent = Consent::Asking;
            self.request(send);
        }
    }

    fn requested(&mut self, refused: Option<&str>, send: &mut dyn FnMut(Ask) -> u64) {
        let Some(reason) = refused else {
            return; // The owner was told; its grant comes as an event.
        };
        if self.consent != Consent::Asking {
            return;
        }
        self.consent = Consent::None;
        if reason.contains(": acquire its lease") {
            // Not owner-only after all, or this client's own block.
            self.gated = false;
            return self.settle(send);
        }
        self.refused = Some(match reason.starts_with("owner_unreachable") {
            true => Refusal::Unreachable,
            false => Refusal::Other,
        });
    }

    fn request(&mut self, send: &mut dyn FnMut(Ask) -> u64) {
        if self.requesting.is_none() {
            self.requesting = Some(send(Ask::Request));
        }
    }

    /// The lease moved to someone else (`false`) or was freed (`true`):
    /// lost, and asked for again once free while wanted (D115).
    pub fn moved(&mut self, freed: bool, send: &mut dyn FnMut(Ask) -> u64) {
        self.drop_hold();
        if freed {
            self.settle(send);
        }
    }

    /// This client's grant on the block began (`true`) or ended. A grant
    /// is used only while the user asked for it (D153 3).
    pub fn granted(&mut self, live: bool, send: &mut dyn FnMut(Ask) -> u64) {
        self.gated = true;
        self.grant = live;
        if live {
            if self.consent == Consent::Asking {
                self.consent = Consent::Taking;
                self.settle(send);
            }
            return;
        }
        // The server took the lease back with the grant.
        self.drop_hold();
        if matches!(self.consent, Consent::Taking | Consent::Asking) {
            self.ended = self.consent == Consent::Taking;
            self.consent = Consent::None;
        }
    }

    /// The user confirmed taking the block over: take it on a live grant,
    /// else ask its owner (D153 3).
    pub fn take_over(&mut self, send: &mut dyn FnMut(Ask) -> u64) {
        self.refused = None;
        self.ended = false;
        match self.grant {
            true => {
                self.consent = Consent::Taking;
                self.settle(send);
            }
            false => {
                self.consent = Consent::Asking;
                self.request(send);
            }
        }
    }

    /// The user stopped waiting: a later grant is not used, and a lease
    /// still on its way is given back when it comes.
    pub fn cancel_ask(&mut self) {
        let waiting = match self.consent {
            Consent::Asking => true,
            Consent::Taking => !self.held,
            Consent::None | Consent::GivenBack => false,
        };
        if waiting {
            self.consent = Consent::None;
        }
    }

    /// The user gave the input back; the grant stays the owner's to end.
    pub fn give_back(&mut self, send: &mut dyn FnMut(Ask) -> u64) {
        self.consent = Consent::GivenBack;
        if self.held {
            send(Ask::Release);
            self.drop_hold();
        }
    }

    /// The connection was taken over (handoff D110): what was asked is
    /// lost, the lease asked for again if wanted. An ask of the owner
    /// stands, as grants survive a reconnect (D119 4), but it or its grant
    /// may have been lost in the gap: the lease is tried as if granted,
    /// and the owner asked again only if that is refused (D153 4).
    pub fn revived(&mut self, send: &mut dyn FnMut(Ask) -> u64) {
        self.drop_hold();
        self.asking = None;
        self.requesting = None;
        self.sizing = None;
        if self.consent == Consent::Asking {
            self.consent = Consent::Taking;
            self.grant = true;
        }
        self.settle(send);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records what was sent, numbering requests from 1.
    #[derive(Default)]
    struct Sent(Vec<Ask>);

    impl Sent {
        fn send(&mut self) -> impl FnMut(Ask) -> u64 + '_ {
            |ask| {
                self.0.push(ask);
                self.0.len() as u64
            }
        }

        fn last(&self) -> (u64, Ask) {
            let n = self.0.len();
            (n as u64, self.0[n - 1])
        }
    }

    const GATED: &str = "input_gated: block 4 takes input only with its owner's grant";

    /// A focused owner-only block whose first ask was refused.
    fn gated(sent: &mut Sent) -> Lease {
        let mut l = Lease::at((80, 24));
        l.want(true, &mut sent.send());
        let (req, ask) = sent.last();
        assert_eq!(ask, Ask::Acquire);
        l.answered(req, Some(GATED), &mut sent.send());
        assert_eq!(l.take(), Take::Rest);
        l
    }

    #[test]
    fn an_open_block_follows_the_focus() {
        let mut sent = Sent::default();
        let mut l = Lease::at((80, 24));
        l.want(true, &mut sent.send());
        l.answered(1, None, &mut sent.send());
        assert!(l.held);
        l.want(false, &mut sent.send());
        assert_eq!(sent.0, [Ask::Acquire, Ask::Release]);
        assert!(!l.held);
    }

    #[test]
    fn every_lost_hold_is_counted_even_when_it_is_regained_at_once() {
        let mut sent = Sent::default();
        let mut l = Lease::at((80, 24));
        l.want(true, &mut sent.send());
        l.answered(1, None, &mut sent.send());
        assert_eq!(l.lost, 0);
        l.revived(&mut sent.send());
        assert_eq!(l.lost, 1, "revival drops the hold");
        l.revived(&mut sent.send());
        assert_eq!(l.lost, 1, "nothing was held to lose");
        l.want(false, &mut sent.send());
        assert_eq!(l.lost, 1);
    }

    #[test]
    fn an_owner_only_block_is_not_asked_for_again_without_a_take_over() {
        let mut sent = Sent::default();
        let mut l = gated(&mut sent);
        l.moved(true, &mut sent.send());
        l.want(false, &mut sent.send());
        l.want(true, &mut sent.send());
        assert_eq!(sent.0, [Ask::Acquire], "no more asks");
    }

    #[test]
    fn take_over_asks_the_owner_and_takes_the_lease_once_granted() {
        let mut sent = Sent::default();
        let mut l = gated(&mut sent);
        l.take_over(&mut sent.send());
        assert_eq!(sent.last().1, Ask::Request);
        assert_eq!(l.take(), Take::Asking);
        l.answered(sent.last().0, None, &mut sent.send());
        assert_eq!(l.take(), Take::Asking, "told is not granted");
        l.granted(true, &mut sent.send());
        let (req, ask) = sent.last();
        assert_eq!(ask, Ask::Acquire);
        l.answered(req, None, &mut sent.send());
        assert_eq!(l.take(), Take::Held);
    }

    #[test]
    fn give_back_releases_and_holds_off_until_the_next_take_over() {
        let mut sent = Sent::default();
        let mut l = gated(&mut sent);
        l.take_over(&mut sent.send());
        l.granted(true, &mut sent.send());
        l.answered(sent.last().0, None, &mut sent.send());
        l.give_back(&mut sent.send());
        assert_eq!(sent.last().1, Ask::Release);
        assert_eq!(l.take(), Take::Rest);
        let before = sent.0.len();
        l.moved(true, &mut sent.send());
        l.want(false, &mut sent.send());
        l.want(true, &mut sent.send());
        assert_eq!(sent.0.len(), before, "given back stays given back");
        // The grant is still live: taking over again takes at once.
        l.take_over(&mut sent.send());
        assert_eq!(sent.last().1, Ask::Acquire);
    }

    #[test]
    fn a_take_over_on_an_ended_grant_falls_back_to_asking() {
        let mut sent = Sent::default();
        let mut l = gated(&mut sent);
        l.take_over(&mut sent.send());
        l.answered(sent.last().0, None, &mut sent.send());
        l.granted(true, &mut sent.send());
        l.answered(sent.last().0, None, &mut sent.send());
        l.give_back(&mut sent.send());
        l.take_over(&mut sent.send());
        let (req, _) = sent.last();
        l.answered(req, Some(GATED), &mut sent.send());
        assert_eq!(sent.last().1, Ask::Request);
        assert_eq!(l.take(), Take::Asking);
    }

    #[test]
    fn a_cancelled_ask_ignores_a_later_grant() {
        let mut sent = Sent::default();
        let mut l = gated(&mut sent);
        l.take_over(&mut sent.send());
        l.cancel_ask();
        assert_eq!(l.take(), Take::Rest);
        let before = sent.0.len();
        l.granted(true, &mut sent.send());
        l.moved(true, &mut sent.send());
        assert_eq!(
            sent.0.len(),
            before,
            "input is never taken without the confirm"
        );
    }

    #[test]
    fn a_refused_ask_says_why_until_the_next_take_over() {
        let mut sent = Sent::default();
        let mut l = gated(&mut sent);
        l.take_over(&mut sent.send());
        let unreachable = "owner_unreachable: block 4's owner can't be asked now";
        l.answered(sent.last().0, Some(unreachable), &mut sent.send());
        assert_eq!(l.take(), Take::Refused(Refusal::Unreachable));
        l.take_over(&mut sent.send());
        assert_eq!(l.take(), Take::Asking);
        l.answered(
            sent.last().0,
            Some("block 4 is orphaned: its owner is gone"),
            &mut sent.send(),
        );
        assert_eq!(l.take(), Take::Refused(Refusal::Other));
    }

    #[test]
    fn an_ended_grant_takes_the_lease_and_says_so() {
        let mut sent = Sent::default();
        let mut l = gated(&mut sent);
        l.take_over(&mut sent.send());
        l.granted(true, &mut sent.send());
        l.answered(sent.last().0, None, &mut sent.send());
        l.granted(false, &mut sent.send());
        assert!(!l.held);
        assert_eq!(l.take(), Take::Ended);
        l.want(true, &mut sent.send());
        assert_eq!(sent.last().1, Ask::Acquire, "the first ask only");
    }

    #[test]
    fn an_open_block_found_on_ask_is_just_leased() {
        let mut sent = Sent::default();
        let mut l = gated(&mut sent);
        l.take_over(&mut sent.send());
        let open = "block 4 takes input from anyone: acquire its lease";
        l.answered(sent.last().0, Some(open), &mut sent.send());
        assert_eq!(sent.last().1, Ask::Acquire);
        assert_eq!(l.take(), Take::Rest);
    }

    #[test]
    fn a_takeover_tries_the_lease_then_asks_the_owner_again() {
        let mut sent = Sent::default();
        let mut l = gated(&mut sent);
        l.take_over(&mut sent.send());
        l.revived(&mut sent.send());
        let (req, ask) = sent.last();
        assert_eq!(ask, Ask::Acquire, "a grant may have come in the gap");
        assert_eq!(l.take(), Take::Asking);
        l.answered(req, Some(GATED), &mut sent.send());
        assert_eq!(sent.last().1, Ask::Request, "the ask may have been lost");
        assert_eq!(l.take(), Take::Asking);
        l.granted(true, &mut sent.send());
        l.answered(sent.last().0, None, &mut sent.send());
        assert_eq!(l.take(), Take::Held);
    }

    #[test]
    fn a_grant_given_in_the_gap_is_used_without_asking_twice() {
        let mut sent = Sent::default();
        let mut l = gated(&mut sent);
        l.take_over(&mut sent.send());
        l.revived(&mut sent.send());
        l.answered(sent.last().0, None, &mut sent.send());
        assert_eq!(l.take(), Take::Held);
        assert_eq!(sent.0.iter().filter(|a| **a == Ask::Request).count(), 1);
    }

    #[test]
    fn a_cancel_while_the_lease_is_on_its_way_gives_it_back() {
        let mut sent = Sent::default();
        let mut l = gated(&mut sent);
        l.take_over(&mut sent.send());
        l.granted(true, &mut sent.send());
        let (req, ask) = sent.last();
        assert_eq!(ask, Ask::Acquire);
        assert_eq!(l.take(), Take::Asking);
        l.cancel_ask();
        assert_eq!(l.take(), Take::Rest);
        l.answered(req, None, &mut sent.send());
        assert_eq!(sent.last().1, Ask::Release);
        assert!(!l.held);
        assert_eq!(l.take(), Take::Rest);
    }

    #[test]
    fn a_grant_waiting_for_the_focus_still_shows_the_ask() {
        let mut sent = Sent::default();
        let mut l = gated(&mut sent);
        l.take_over(&mut sent.send());
        l.want(false, &mut sent.send());
        l.granted(true, &mut sent.send());
        assert_eq!(sent.last().1, Ask::Request, "nothing taken unfocused");
        assert_eq!(l.take(), Take::Asking);
        l.want(true, &mut sent.send());
        l.answered(sent.last().0, None, &mut sent.send());
        assert_eq!(l.take(), Take::Held);
    }

    #[test]
    fn cancel_does_not_undo_a_held_take_over() {
        let mut sent = Sent::default();
        let mut l = gated(&mut sent);
        l.take_over(&mut sent.send());
        l.granted(true, &mut sent.send());
        l.answered(sent.last().0, None, &mut sent.send());
        l.cancel_ask();
        assert_eq!(l.take(), Take::Held, "Give back ends a held take-over");
    }
}
