//! Battery: two packs of Molicel INR-21700-P42A cells, a BMS, and the dock
//! charger's CC-CV profile.
//!
//! Cell numbers are from the Molicel product data sheet (index id
//! `molicel-p42a`). The pack layout (6S1P, two packs in parallel) is a design
//! decision [D]: each pack stays under the 100 Wh air-shipping threshold
//! (PLAN §5.4, UN 38.3) and the pair matches the 190 Wh budget.
//!
//! The charge model is CC-CV: constant current at the data sheet's standard
//! charge current until the cell reaches 4.2 V, then a constant-voltage phase
//! whose current decays exponentially to the 50 mA cut-off. The data sheet
//! gives the standard charge time (1.5 h), not the CC/CV split, so the
//! switch-over state of charge and the CV time constant are fitted so that a
//! full charge from empty takes exactly that time and ends at that cut-off
//! current [P].

#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub name: &'static str,
    pub capacity_ah: f64,
    pub capacity_min_ah: f64,
    pub energy_wh: f64,
    pub energy_min_wh: f64,
    pub nominal_v: f64,
    pub charge_v: f64,
    pub cutoff_v: f64,
    pub std_charge_a: f64,
    pub std_charge_h: f64,
    pub charge_cut_a: f64,
    pub dc_resistance_ohm: f64,
    pub max_discharge_a: f64,
    pub charge_temp_c: [f64; 2],
    pub gravimetric_wh_kg: f64,
}

/// Molicel INR-21700-P42A product data sheet (typical values unless "min").
pub const P42A: Cell = Cell {
    name: "Molicel INR-21700-P42A",
    capacity_ah: 4.2,
    capacity_min_ah: 4.0,
    energy_wh: 15.5,
    energy_min_wh: 14.7,
    nominal_v: 3.6,
    charge_v: 4.2,
    cutoff_v: 2.5,
    std_charge_a: 4.2,
    std_charge_h: 1.5,
    charge_cut_a: 0.05,
    dc_resistance_ohm: 0.016,
    max_discharge_a: 45.0,
    charge_temp_c: [0.0, 45.0],
    gravimetric_wh_kg: 230.0,
};

#[derive(Clone, Copy, Debug)]
pub struct BatteryDesign {
    pub cell: Cell,
    pub series: u32,
    pub parallel: u32,
    pub packs: u32,
    /// Dock charger conversion efficiency, mains to battery [D].
    pub charger_efficiency: f64,
    /// Output rating of the dock supply [D]. On the dock it powers the
    /// robot's loads directly (power path) and charges the battery.
    pub dock_supply_rating_w: f64,
    /// Ambient temperature at the dock, for the BMS charge window [D].
    pub dock_ambient_c: f64,
    /// Return to the dock below this state of charge [D].
    pub return_soc: f64,
    /// Keep this reserve after the energy needed to drive back [D].
    pub reserve_soc: f64,
}

pub const BATTERY: BatteryDesign = BatteryDesign {
    cell: P42A,
    series: 6,
    parallel: 1,
    packs: 2,
    charger_efficiency: 0.92,
    dock_supply_rating_w: 250.0,
    dock_ambient_c: 21.0,
    return_soc: 0.30,
    reserve_soc: 0.10,
};

/// The fitted CC-CV profile of one cell string.
#[derive(Clone, Copy, Debug)]
pub struct ChargeProfile {
    /// State of charge where the cell reaches the charge voltage.
    pub cc_until_soc: f64,
    /// Time constant of the CV current decay, hours.
    pub cv_tau_h: f64,
}

impl BatteryDesign {
    pub fn cells(&self) -> u32 {
        self.series * self.parallel * self.packs
    }
    pub fn pack_energy_wh(&self) -> f64 {
        self.cell.energy_wh * (self.series * self.parallel) as f64
    }
    pub fn energy_wh(&self) -> f64 {
        self.pack_energy_wh() * self.packs as f64
    }
    pub fn energy_min_wh(&self) -> f64 {
        self.cell.energy_min_wh * self.cells() as f64
    }
    pub fn capacity_ah(&self) -> f64 {
        self.cell.capacity_ah * (self.parallel * self.packs) as f64
    }
    /// Energy per ampere-hour of the pack bus (data sheet Wh / Ah per cell × series).
    pub fn volts_per_ah(&self) -> f64 {
        self.cell.energy_wh / self.cell.capacity_ah * self.series as f64
    }
    pub fn bus_v(&self) -> [f64; 3] {
        let s = self.series as f64;
        [self.cell.cutoff_v * s, self.cell.nominal_v * s, self.cell.charge_v * s]
    }
    pub fn cell_mass_kg(&self) -> f64 {
        self.cell.energy_wh / self.cell.gravimetric_wh_kg * self.cells() as f64
    }

    /// CC/CV split fitted to the standard charge time and the cut-off current.
    pub fn profile(&self) -> ChargeProfile {
        let c = &self.cell;
        let r = c.charge_cut_a / c.std_charge_a;
        let full_cc_h = c.capacity_ah / c.std_charge_a;
        let tau = (c.std_charge_h - full_cc_h) / ((1.0 / r).ln() - (1.0 - r));
        ChargeProfile { cc_until_soc: 1.0 - c.std_charge_a * tau * (1.0 - r) / c.capacity_ah, cv_tau_h: tau }
    }

    /// Battery charge current (all strings) at a state of charge, amperes.
    /// Zero outside the BMS charge-temperature window or once at the cut-off.
    pub fn charge_current(&self, soc: f64, ambient_c: f64) -> f64 {
        let c = &self.cell;
        if ambient_c < c.charge_temp_c[0] || ambient_c > c.charge_temp_c[1] || soc >= 1.0 {
            return 0.0;
        }
        let p = self.profile();
        let strings = (self.parallel * self.packs) as f64;
        let per_cell = if soc < p.cc_until_soc {
            c.std_charge_a
        } else {
            // In CV the charge left is I(t)·τ·(1 − r·…): invert Q_left = I·τ − I_cut·τ.
            let q_left_ah = (1.0 - soc) * c.capacity_ah;
            (q_left_ah / p.cv_tau_h + c.charge_cut_a).min(c.std_charge_a)
        };
        if per_cell <= c.charge_cut_a + 1e-9 {
            0.0
        } else {
            per_cell * strings
        }
    }

    /// Power drawn from the dock supply while charging at `soc`, watts.
    pub fn dock_supply_w(&self, soc: f64) -> f64 {
        self.charge_current(soc, self.dock_ambient_c) * self.bus_v()[2] / self.charger_efficiency
    }

    /// Time to charge from `soc0` to `soc1` at the dock, hours (simulated with 10 s steps).
    pub fn charge_time_h(&self, soc0: f64, soc1: f64) -> f64 {
        let dt = 10.0 / 3600.0;
        let (mut soc, mut t) = (soc0, 0.0);
        while soc < soc1 {
            let i = self.charge_current(soc, self.dock_ambient_c);
            if i <= 0.0 {
                break;
            }
            soc += i * dt / self.capacity_ah();
            t += dt;
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_stay_under_the_air_shipping_threshold() {
        assert!(BATTERY.pack_energy_wh() < 100.0, "{}", BATTERY.pack_energy_wh());
        assert!((BATTERY.energy_wh() - 186.0).abs() < 1e-9);
    }

    #[test]
    fn fitted_profile_reproduces_the_standard_charge_time() {
        let t = BATTERY.charge_time_h(0.0, 1.0);
        assert!((t - P42A.std_charge_h).abs() < 0.03, "full charge takes {t} h");
        let p = BATTERY.profile();
        assert!(p.cc_until_soc > 0.8 && p.cc_until_soc < 0.9, "{p:?}");
    }

    #[test]
    fn no_charge_outside_the_temperature_window() {
        assert_eq!(BATTERY.charge_current(0.5, -5.0), 0.0);
        assert_eq!(BATTERY.charge_current(0.5, 50.0), 0.0);
        assert!((BATTERY.charge_current(0.5, 21.0) - 8.4).abs() < 1e-9);
    }
}
