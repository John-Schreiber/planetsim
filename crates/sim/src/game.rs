//! The player's ledger: credits earned from the biosphere and milestones,
//! and spent on actions. The amounts come from the Luau rules (crates/rules);
//! the ledger lives in the World so it is saved and loaded with it.

/// Starting credits: enough for a few brush strokes and one small strike.
pub const START_CREDITS: f64 = 500.0;
/// Entries kept for the panel.
const KEEP: usize = 40;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Ledger {
    pub credits: f64,
    pub earned: f64,
    pub spent: f64,
    /// Milestones already paid for (count of `life.milestones` seen).
    pub milestones_paid: u32,
    /// Traits whose first appearance has been paid for (`rules.discovery`).
    pub discoveries_paid: crate::traits::Mask,
    /// Latest entries, oldest first.
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    pub myr: f64,
    /// Positive earned, negative spent.
    pub amount: f64,
    pub what: String,
}

impl Default for Ledger {
    fn default() -> Self {
        Ledger { credits: START_CREDITS, earned: 0.0, spent: 0.0, milestones_paid: 0, discoveries_paid: 0, entries: Vec::new() }
    }
}

impl Ledger {
    /// Steady income (not itemised: it would flood the entries).
    pub fn earn(&mut self, amount: f64) {
        let a = amount.max(0.0);
        self.credits += a;
        self.earned += a;
    }

    /// A one-off reward, itemised.
    pub fn reward(&mut self, myr: f64, amount: f64, what: impl Into<String>) {
        self.earn(amount);
        self.push(Entry { myr, amount, what: what.into() });
    }

    /// Pay for an action if there is enough; false (and nothing taken) if not.
    pub fn spend(&mut self, myr: f64, amount: f64, what: impl Into<String>) -> bool {
        let a = amount.max(0.0);
        if a > self.credits {
            return false;
        }
        self.credits -= a;
        self.spent += a;
        self.push(Entry { myr, amount: -a, what: what.into() });
        true
    }

    /// Override the credit balance (for dev/test flags).
    pub fn set_credits(&mut self, credits: f64) {
        self.credits = credits;
    }

    /// Pay rewards for newly reached milestones and newly discovered traits,
    /// using caller-supplied pricing callbacks. Returns player-facing notes
    /// for each positive reward paid.
    pub fn pay_new_rewards(
        &mut self,
        life: &crate::evolution::Evolution,
        now_myr: f64,
        mut milestone_bonus: impl FnMut(&str, f64) -> f64,
        mut discovery_bonus: impl FnMut(&crate::traits::TraitSpec, f64) -> f64,
    ) -> Vec<String> {
        let mut notes = Vec::new();
        let reached = life.reached.len() as u32;
        while self.milestones_paid < reached {
            let r = &life.reached[self.milestones_paid as usize];
            let m = &crate::milestones::milestones()[r.milestone as usize];
            let bonus = milestone_bonus(&m.key, r.time_myr);
            if bonus > 0.0 {
                self.reward(r.time_myr, bonus, &m.title);
                notes.push(format!("{}: +{bonus:.0} credits", m.title));
            }
            self.milestones_paid += 1;
        }
        // First appearances of any trait, in table order.
        let new = life.discovered & !self.discoveries_paid;
        if new != 0 {
            let table = life.table();
            for k in 0..table.len() {
                if new & crate::traits::bit(k) == 0 {
                    continue;
                }
                let spec = table.get(k);
                let pay = discovery_bonus(spec, now_myr);
                if pay > 0.0 {
                    let what = format!("first {}", spec.name);
                    self.reward(now_myr, pay, &what);
                    notes.push(format!("{what}: +{pay:.0} credits"));
                }
            }
            self.discoveries_paid |= new;
        }
        notes
    }

    fn push(&mut self, e: Entry) {
        self.entries.push(e);
        if self.entries.len() > KEEP {
            self.entries.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spending_needs_credits() {
        let mut l = Ledger::default();
        assert!(!l.spend(0.0, START_CREDITS + 1.0, "too much"));
        assert_eq!(l.credits, START_CREDITS);
        assert!(l.spend(0.0, 100.0, "strike"));
        l.reward(1.0, 50.0, "first fliers");
        assert_eq!(l.credits, START_CREDITS - 50.0);
        assert_eq!(l.entries.len(), 2);
    }
}
