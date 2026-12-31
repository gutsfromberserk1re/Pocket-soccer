//! Google ads skeleton. Nothing is loaded or shown yet.
//! AdMob covers Android/iOS only, so the real backend belongs to the Android port
//! (Google Mobile Ads SDK called through JNI). Desktop builds use `NoAds`.

#[derive(Clone, Copy)]
pub enum AdSlot { MenuBanner, HalfTime, FullTime }

pub trait AdProvider {
    fn show(&mut self, slot: AdSlot) -> Result<(), &'static str>;
}

#[derive(Default)]
pub struct NoAds;

impl AdProvider for NoAds {
    fn show(&mut self, _: AdSlot) -> Result<(), &'static str> { Err("ads disabled") }
}

/// Google's public test ad units. Replace with your own only for release.
pub struct AdMob;

impl AdMob {
    pub fn unit_id(slot: AdSlot) -> &'static str {
        match slot {
            AdSlot::MenuBanner => "ca-app-pub-3940256099942544/6300978111",
            AdSlot::HalfTime | AdSlot::FullTime => "ca-app-pub-3940256099942544/1033173712",
        }
    }
}

impl AdProvider for AdMob {
    fn show(&mut self, _slot: AdSlot) -> Result<(), &'static str> {
        // TODO(android): initialise the SDK, get user consent, load and show Self::unit_id(_slot).
        Err("AdMob not connected yet")
    }
}
