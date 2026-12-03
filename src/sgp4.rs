//! SGP4 (near-earth) propagator, TLE and CelesTrak CSV parsing.
//!
//! Port of the near-earth branch of Vallado's SGP4 (sgp4init + sgp4) with
//! WGS-72 constants and opsmode 'i' (improved). Reference: the Python `sgp4`
//! package `propagation.py` / Vallado 2006, "Revisiting Spacetrack Report #3".
//!
//! Deep space (period >= 225 min) is not implemented; the near-earth
//! equations are run for all orbits instead. // shortcut: no SDP4 lunar/solar
//! terms, GEO/GPS positions approximate

use std::f64::consts::{PI, TAU};

// ---------------------------------------------------------------------------
// WGS-72 constants
// ---------------------------------------------------------------------------
const MU: f64 = 398600.8; // km^3/s^2
const RADIUSEARTHKM: f64 = 6378.135;
const J2: f64 = 0.001082616;
const J3: f64 = -0.00000253881;
const J4: f64 = -0.00000165597;
const J3OJ2: f64 = J3 / J2;
const X2O3: f64 = 2.0 / 3.0;

fn xke() -> f64 {
    60.0 / (RADIUSEARTHKM * RADIUSEARTHKM * RADIUSEARTHKM / MU).sqrt()
}
fn vkmpersec() -> f64 {
    RADIUSEARTHKM * xke() / 60.0
}

/// Elements of a satellite, sufficient to build an SGP4 propagator.
#[derive(Clone, Debug)]
pub struct Elements {
    pub name: String,
    pub norad: u32,
    pub epoch_jd: f64,
    pub bstar: f64,
    pub inclination_deg: f64,
    pub raan_deg: f64,
    pub eccentricity: f64,
    pub arg_perigee_deg: f64,
    pub mean_anomaly_deg: f64,
    pub mean_motion_rev_day: f64,
}

/// Minutes between `jd` and the element epoch.
pub fn epoch_minutes(e: &Elements, jd: f64) -> f64 {
    (jd - e.epoch_jd) * 1440.0
}

// ---------------------------------------------------------------------------
// Julian date helpers
// ---------------------------------------------------------------------------

/// Julian date at 0h UTC of the given Gregorian calendar date.
fn jd_ymd(y: i32, m: u32, d: u32) -> f64 {
    let (mut yy, mut mm) = (y as f64, m as f64);
    if mm <= 2.0 {
        yy -= 1.0;
        mm += 12.0;
    }
    let a = (yy / 100.0).floor();
    let b = 2.0 - a + (a / 4.0).floor();
    (365.25 * (yy + 4716.0)).floor() + (30.6001 * (mm + 1.0)).floor() + d as f64 + b
        - 1524.5
}

/// Parse a TLE 2-digit year + fractional day-of-year (e.g. `00179.78495062`).
fn parse_tle_epoch(yddd: &str) -> Result<f64, String> {
    let s = yddd.trim();
    if s.len() < 5 {
        return Err(format!("bad TLE epoch {s:?}"));
    }
    let yy: i32 = s[..2].parse().map_err(|_| format!("bad TLE epoch year {s:?}"))?;
    let year = if yy < 57 { 2000 + yy } else { 1900 + yy };
    let doy: f64 = s[2..]
        .trim()
        .parse()
        .map_err(|_| format!("bad TLE epoch day {s:?}"))?;
    Ok(jd_ymd(year, 1, 1) + (doy - 1.0))
}

/// Parse an ISO-8601 UTC epoch such as `2026-12-02T19:29:51.131040` (a
/// trailing `Z` or numeric offset is accepted and ignored).
fn parse_iso_epoch(s: &str) -> Option<f64> {
    let s = s.trim();
    let (date, time) = s.split_once('T').or_else(|| s.split_once(' '))?;
    let mut dp = date.split('-');
    let y: i32 = dp.next()?.trim().parse().ok()?;
    let mo: u32 = dp.next()?.trim().parse().ok()?;
    let d: u32 = dp.next()?.trim().parse().ok()?;
    let time = time.trim_end_matches(['Z', 'z']);
    let time = match time.find(['+', '-']) {
        Some(i) => &time[..i],
        None => time,
    };
    let mut tp = time.split(':');
    let h: f64 = tp.next()?.trim().parse().ok()?;
    let mi: f64 = tp.next().unwrap_or("0").trim().parse().ok()?;
    let sec: f64 = tp.next().unwrap_or("0").trim().parse().ok()?;
    let frac = (h * 3600.0 + mi * 60.0 + sec) / 86400.0;
    Some(jd_ymd(y, mo, d) + frac)
}

// ---------------------------------------------------------------------------
// TLE parsing
// ---------------------------------------------------------------------------

/// Parse a Vallado TLE exponent field such as `28098-4` (= 0.28098e-4).
fn parse_bstar_field(f: &str) -> Result<f64, String> {
    let s = f.trim();
    if s.is_empty() {
        return Ok(0.0);
    }
    let bytes = s.as_bytes();
    let (sign, rest) = match bytes[0] {
        b'-' => (-1.0, &s[1..]),
        b'+' => (1.0, &s[1..]),
        _ => (1.0, s),
    };
    if rest.len() < 3 {
        return Err(format!("bad BSTAR field {f:?}"));
    }
    // Last two characters are exponent sign + digit (e.g. "-4").
    let split = rest.len() - 2;
    let mant: f64 = rest[..split]
        .trim()
        .parse()
        .map_err(|_| format!("bad BSTAR mantissa {f:?}"))?;
    let exp: i32 = rest[split..]
        .trim()
        .parse()
        .map_err(|_| format!("bad BSTAR exponent {f:?}"))?;
    Ok(sign * mant * 1.0e-5 * 10f64.powi(exp))
}

fn field<'a>(line: &'a str, a: usize, b: usize) -> Result<&'a str, String> {
    line.get(a..b)
        .ok_or_else(|| format!("TLE line too short ({} chars)", line.len()))
}

fn parse_num<T: std::str::FromStr>(s: &str, what: &str) -> Result<T, String> {
    s.trim()
        .parse()
        .map_err(|_| format!("bad {what} field {s:?}"))
}

/// Parse a fixed-column two-line element set. `name` is left empty.
pub fn parse_tle(line1: &str, line2: &str) -> Result<Elements, String> {
    let line1 = line1.trim_end_matches(['\r', '\n']);
    let line2 = line2.trim_end_matches(['\r', '\n']);
    if line1.len() < 61 {
        return Err(format!("TLE line 1 too short: {line1:?}"));
    }
    if line2.len() < 63 {
        return Err(format!("TLE line 2 too short: {line2:?}"));
    }
    if !line1.starts_with('1') || !line2.starts_with('2') {
        return Err("TLE lines must start with '1' and '2'".to_string());
    }

    let norad: u32 = parse_num(field(line1, 2, 7)?, "norad")?;
    let epoch_jd = parse_tle_epoch(field(line1, 18, 32)?)?;
    let bstar = parse_bstar_field(field(line1, 53, 61)?)?;

    let inclination_deg: f64 = parse_num(field(line2, 8, 16)?, "inclination")?;
    let raan_deg: f64 = parse_num(field(line2, 17, 25)?, "raan")?;
    let ecc_field: f64 = parse_num(field(line2, 26, 33)?, "eccentricity")?;
    let eccentricity = ecc_field * 1.0e-7;
    let arg_perigee_deg: f64 = parse_num(field(line2, 34, 42)?, "argument of perigee")?;
    let mean_anomaly_deg: f64 = parse_num(field(line2, 43, 51)?, "mean anomaly")?;
    let mean_motion_rev_day: f64 = parse_num(field(line2, 52, 63)?, "mean motion")?;

    Ok(Elements {
        name: String::new(),
        norad,
        epoch_jd,
        bstar,
        inclination_deg,
        raan_deg,
        eccentricity,
        arg_perigee_deg,
        mean_anomaly_deg,
        mean_motion_rev_day,
    })
}

// ---------------------------------------------------------------------------
// CelesTrak CSV parsing
// ---------------------------------------------------------------------------

/// Split one CSV line into fields, honouring double-quoted fields (which may
/// contain commas; `""` is an escaped quote).
fn split_csv(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else {
            match c {
                '"' => in_quotes = true,
                ',' => out.push(std::mem::take(&mut cur)),
                _ => cur.push(c),
            }
        }
    }
    out.push(cur);
    out
}

/// Parse a CelesTrak `gp.php?FORMAT=csv` style document. Columns are looked up
/// by header name; malformed rows are skipped.
pub fn parse_celestrak_csv(s: &str) -> Vec<Elements> {
    let mut lines = s.lines();
    let header_line = match lines.find(|l| !l.trim().is_empty()) {
        Some(l) => l,
        None => return Vec::new(),
    };
    let header = split_csv(header_line);
    let col = |name: &str| header.iter().position(|h| h.trim() == name);

    let (i_name, i_norad, i_epoch, i_mm, i_ecc, i_inc, i_raan, i_argp, i_m, i_bstar) = match (
        col("OBJECT_NAME"),
        col("NORAD_CAT_ID"),
        col("EPOCH"),
        col("MEAN_MOTION"),
        col("ECCENTRICITY"),
        col("INCLINATION"),
        col("RA_OF_ASC_NODE"),
        col("ARG_OF_PERICENTER"),
        col("MEAN_ANOMALY"),
        col("BSTAR"),
    ) {
        (Some(a), Some(b), Some(c), Some(d), Some(e), Some(f), Some(g), Some(h), Some(i), Some(j)) => {
            (a, b, c, d, e, f, g, h, i, j)
        }
        _ => return Vec::new(),
    };

    let mut out = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let f = split_csv(line);
        let get = |i: usize| f.get(i).map(|s| s.trim()).unwrap_or("");

        let name = get(i_name).to_string();
        let norad = match get(i_norad).parse::<u32>() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let epoch_jd = match parse_iso_epoch(get(i_epoch)) {
            Some(v) => v,
            None => continue,
        };
        let parse = |i: usize| get(i).parse::<f64>().ok();
        let (mean_motion_rev_day, eccentricity, inclination_deg, raan_deg, arg_perigee_deg, mean_anomaly_deg, bstar) = match (
            parse(i_mm),
            parse(i_ecc),
            parse(i_inc),
            parse(i_raan),
            parse(i_argp),
            parse(i_m),
            parse(i_bstar),
        ) {
            (Some(a), Some(b), Some(c), Some(d), Some(e), Some(f), Some(g)) => (a, b, c, d, e, f, g),
            _ => continue,
        };

        out.push(Elements {
            name,
            norad,
            epoch_jd,
            bstar,
            inclination_deg,
            raan_deg,
            eccentricity,
            arg_perigee_deg,
            mean_anomaly_deg,
            mean_motion_rev_day,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Propagator
// ---------------------------------------------------------------------------

/// Initialised near-earth SGP4 propagator.
pub struct Propagator {
    // mean elements at epoch (radians / per-minute units)
    ecco: f64,
    inclo: f64,
    nodeo: f64,
    argpo: f64,
    mo: f64,
    bstar: f64,
    no_unkozai: f64,

    isimp: bool,

    // near-earth common variables from sgp4init
    con41: f64,
    x1mth2: f64,
    x7thm1: f64,
    cc1: f64,
    cc4: f64,
    cc5: f64,
    d2: f64,
    d3: f64,
    d4: f64,
    delmo: f64,
    eta: f64,
    argpdot: f64,
    omgcof: f64,
    sinmao: f64,
    t2cof: f64,
    t3cof: f64,
    t4cof: f64,
    t5cof: f64,
    mdot: f64,
    nodedot: f64,
    nodecf: f64,
    xlcof: f64,
    aycof: f64,
    xmcof: f64,
}

impl Propagator {
    /// Run the near-earth portion of `sgp4init`.
    pub fn new(e: &Elements) -> Result<Self, String> {
        let ecco = e.eccentricity;
        if !(ecco.is_finite() && ecco >= 0.0 && ecco < 1.0) {
            return Err(format!("eccentricity out of range: {ecco}"));
        }
        let inclo = e.inclination_deg.to_radians();
        let nodeo = e.raan_deg.to_radians();
        let argpo = e.arg_perigee_deg.to_radians();
        let mo = e.mean_anomaly_deg.to_radians();
        let no_kozai = e.mean_motion_rev_day * TAU / 1440.0;
        if !(no_kozai.is_finite() && no_kozai > 0.0) {
            return Err(format!("bad mean motion: {}", e.mean_motion_rev_day));
        }
        let bstar = e.bstar;

        let xke = xke();
        let vkmpersec = vkmpersec();

        // ---------------------------- initl ---------------------------------
        let eccsq = ecco * ecco;
        let omeosq = 1.0 - eccsq;
        let rteosq = omeosq.sqrt();
        let cosio = inclo.cos();
        let cosio2 = cosio * cosio;

        // un-Kozai the mean motion
        let ak = (xke / no_kozai).powf(X2O3);
        let d1 = 0.75 * J2 * (3.0 * cosio2 - 1.0) / (rteosq * omeosq);
        let mut del = d1 / (ak * ak);
        let adel = ak * (1.0 - del * del - del * (1.0 / 3.0 + 134.0 * del * del / 81.0));
        del = d1 / (adel * adel);
        let no_unkozai = no_kozai / (1.0 + del);

        let ao = (xke / no_unkozai).powf(X2O3);
        let sinio = inclo.sin();
        let po = ao * omeosq;
        let con42 = 1.0 - 5.0 * cosio2;
        let con41 = -con42 - cosio2 - cosio2;
        let ainv = 1.0 / ao;
        let posq = po * po;
        let rp = ao * (1.0 - ecco);

        // Period check: >= 225 min is deep space. // shortcut: no SDP4
        // lunar/solar terms, GEO/GPS positions approximate
        let isimp = rp < (220.0 / RADIUSEARTHKM + 1.0);

        // ----------------------- drag / secular coefficients ----------------
        let ss = 78.0 / RADIUSEARTHKM + 1.0;
        let qzms2t = ((120.0 - 78.0) / RADIUSEARTHKM).powi(4);

        let qzms24;
        let sfour;
        let perige = (rp - 1.0) * RADIUSEARTHKM;
        if perige < 156.0 {
            let mut sfour0 = perige - 78.0;
            if perige < 98.0 {
                sfour0 = 20.0;
            }
            qzms24 = ((120.0 - sfour0) / RADIUSEARTHKM).powi(4);
            sfour = sfour0 / RADIUSEARTHKM + 1.0;
        } else {
            qzms24 = qzms2t;
            sfour = ss;
        }

        let pinvsq = 1.0 / posq;
        let tsi = 1.0 / (ao - sfour);
        let eta = ao * ecco * tsi;
        let etasq = eta * eta;
        let eeta = ecco * eta;
        let psisq = (1.0 - etasq).abs();
        let coef = qzms24 * tsi.powi(4);
        let coef1 = coef / psisq.powf(3.5);

        let cc2 = coef1
            * no_unkozai
            * (ao * (1.0 + 1.5 * etasq + eeta * (4.0 + etasq))
                + 0.375 * J2 * tsi / psisq * con41 * (8.0 + 3.0 * etasq * (8.0 + etasq)));
        let cc1 = bstar * cc2;

        let cc3 = if ecco > 1.0e-4 {
            -2.0 * coef * tsi * J3OJ2 * no_unkozai * sinio / ecco
        } else {
            0.0
        };
        let x1mth2 = 1.0 - cosio2;
        let cc4 = 2.0 * no_unkozai * coef1 * ao * omeosq
            * (eta * (2.0 + 0.5 * etasq)
                + ecco * (0.5 + 2.0 * etasq)
                - J2 * tsi / (ao * psisq)
                    * (-3.0 * con41 * (1.0 - 2.0 * eeta + etasq * (1.5 - 0.5 * eeta))
                        + 0.75 * x1mth2 * (2.0 * etasq - eeta * (1.0 + etasq))
                            * (2.0 * argpo).cos()));
        let cc5 = 2.0 * coef1 * ao * omeosq * (1.0 + 2.75 * (etasq + eeta) + eeta * etasq);

        let cosio4 = cosio2 * cosio2;
        let temp1 = 1.5 * J2 * pinvsq * no_unkozai;
        let temp2 = 0.5 * temp1 * J2 * pinvsq;
        let temp3 = -0.46875 * J4 * pinvsq * pinvsq * no_unkozai;
        let mdot = no_unkozai
            + 0.5 * temp1 * rteosq * con41
            + 0.0625 * temp2 * rteosq * (13.0 - 78.0 * cosio2 + 137.0 * cosio4);
        let argpdot = -0.5 * temp1 * con42
            + 0.0625 * temp2 * (7.0 - 114.0 * cosio2 + 395.0 * cosio4)
            + temp3 * (3.0 - 36.0 * cosio2 + 49.0 * cosio4);
        let xhdot1 = -temp1 * cosio;
        let nodedot = xhdot1
            + (0.5 * temp2 * (4.0 - 19.0 * cosio2) + 2.0 * temp3 * (3.0 - 7.0 * cosio2))
                * cosio;

        let omgcof = bstar * cc3 * argpo.cos();
        let xmcof = if ecco > 1.0e-4 {
            -X2O3 * coef * bstar / eeta
        } else {
            0.0
        };
        let nodecf = 3.5 * omeosq * xhdot1 * cc1;
        let t2cof = 1.5 * cc1;

        let xlcof = if (cosio + 1.0).abs() > 1.5e-12 {
            -0.25 * J3OJ2 * sinio * (3.0 + 5.0 * cosio) / (1.0 + cosio)
        } else {
            -0.25 * J3OJ2 * sinio * (3.0 + 5.0 * cosio) / 1.5e-12
        };
        let aycof = -0.5 * J3OJ2 * sinio;
        let delmotemp = 1.0 + eta * mo.cos();
        let delmo = delmotemp * delmotemp * delmotemp;
        let sinmao = mo.sin();
        let x7thm1 = 7.0 * cosio2 - 1.0;

        // ------------------ higher-order drag terms (not simple) ------------
        let (mut d2, mut d3, mut d4) = (0.0, 0.0, 0.0);
        let (mut t3cof, mut t4cof, mut t5cof) = (0.0, 0.0, 0.0);
        if !isimp {
            let cc1sq = cc1 * cc1;
            d2 = 4.0 * ao * tsi * cc1sq;
            let temp = d2 * tsi * cc1 / 3.0;
            d3 = (17.0 * ao + sfour) * temp;
            d4 = 0.5 * temp * ao * tsi * (221.0 * ao + 31.0 * sfour) * cc1;
            t3cof = d2 + 2.0 * cc1sq;
            t4cof = 0.25 * (3.0 * d3 + cc1 * (12.0 * d2 + 10.0 * cc1sq));
            t5cof = 0.2 * (3.0 * d4
                + 12.0 * cc1 * d3
                + 6.0 * d2 * d2
                + 15.0 * cc1sq * (2.0 * d2 + cc1sq));
        }

        let _ = ainv; // kept for parity with the reference listing

        Ok(Propagator {
            ecco,
            inclo,
            nodeo,
            argpo,
            mo,
            bstar,
            no_unkozai,
            isimp,
            con41,
            x1mth2,
            x7thm1,
            cc1,
            cc4,
            cc5,
            d2,
            d3,
            d4,
            delmo,
            eta,
            argpdot,
            omgcof,
            sinmao,
            t2cof,
            t3cof,
            t4cof,
            t5cof,
            mdot,
            nodedot,
            nodecf,
            xlcof,
            aycof,
            xmcof,
        })
    }

    /// Propagate `minutes_since_epoch` minutes past epoch. Returns TEME
    /// position (km) and velocity (km/s).
    pub fn propagate(&self, minutes_since_epoch: f64) -> Result<([f64; 3], [f64; 3]), String> {
        let xke = xke();
        let vkmpersec = vkmpersec();
        let t = minutes_since_epoch;

        // ------------------- secular gravity + drag -------------------------
        let xmdf = self.mo + self.mdot * t;
        let argpdf = self.argpo + self.argpdot * t;
        let nodedf = self.nodeo + self.nodedot * t;

        let argpm = argpdf;
        let mut mm = xmdf;
        let t2 = t * t;
        let mut nodem = nodedf + self.nodecf * t2;
        let mut tempa = 1.0 - self.cc1 * t;
        let mut tempe = self.bstar * self.cc4 * t;
        let mut templ = self.t2cof * t2;

        let mut argpm = argpm;
        if !self.isimp {
            let delomg = self.omgcof * t;
            let delmtemp = 1.0 + self.eta * xmdf.cos();
            let delm = self.xmcof * (delmtemp * delmtemp * delmtemp - self.delmo);
            let temp = delomg + delm;
            mm += temp;
            argpm -= temp;
            let t3 = t2 * t;
            let t4 = t3 * t;
            tempa = tempa - self.d2 * t2 - self.d3 * t3 - self.d4 * t4;
            tempe = tempe + self.bstar * self.cc5 * (mm.sin() - self.sinmao);
            templ = templ + self.t3cof * t3 + t4 * (self.t4cof + t * self.t5cof);
        }

        let mut nm = self.no_unkozai;
        let mut em = self.ecco;
        let inclm = self.inclo;

        if nm <= 0.0 {
            return Err("mean motion is not positive".to_string());
        }

        let mut am = (xke / nm).powf(X2O3) * tempa * tempa;
        nm = xke / am.powf(1.5);
        em -= tempe;

        if em >= 1.0 || em < -0.001 {
            return Err(format!("eccentricity out of range: {em}"));
        }
        if em < 1.0e-6 {
            em = 1.0e-6;
        }

        mm += self.no_unkozai * templ;
        let mut xlm = mm + argpm + nodem;
        let emsq = em * em;

        nodem %= TAU;
        argpm %= TAU;
        xlm %= TAU;
        mm = (xlm - argpm - nodem) % TAU;

        // -------------------- long period periodics -------------------------
        let sinim = inclm.sin();
        let cosim = inclm.cos();

        // no deep-space periodic corrections (near-earth shortcut)
        let ep = em;
        let xincp = inclm;
        let argpp = argpm;
        let nodep = nodem;
        let mp = mm;
        let sinip = sinim;
        let cosip = cosim;

        let axnl = ep * argpp.cos();
        let temp = 1.0 / (am * (1.0 - ep * ep));
        let aynl = ep * argpp.sin() + temp * self.aycof;
        let xl = mp + argpp + nodep + temp * self.xlcof * axnl;

        // --------------------- solve Kepler's equation ----------------------
        let u = (xl - nodep) % TAU;
        let mut eo1 = u;
        let mut sineo1 = 0.0f64;
        let mut coseo1 = 0.0f64;
        let mut ktr = 1;
        while ktr <= 10 {
            sineo1 = eo1.sin();
            coseo1 = eo1.cos();
            let mut tem5 = 1.0 - coseo1 * axnl - sineo1 * aynl;
            tem5 = (u - aynl * coseo1 + axnl * sineo1 - eo1) / tem5;
            if tem5.abs() >= 0.95 {
                tem5 = if tem5 > 0.0 { 0.95 } else { -0.95 };
            }
            eo1 += tem5;
            if tem5.abs() < 1.0e-12 {
                break;
            }
            ktr += 1;
        }
        // recompute sin/cos at the final iterate
        sineo1 = eo1.sin();
        coseo1 = eo1.cos();

        // ------------- short period preliminary quantities ------------------
        let ecose = axnl * coseo1 + aynl * sineo1;
        let esine = axnl * sineo1 - aynl * coseo1;
        let el2 = axnl * axnl + aynl * aynl;
        let pl = am * (1.0 - el2);
        if pl < 0.0 {
            return Err("semi-latus rectum is negative".to_string());
        }

        let rl = am * (1.0 - ecose);
        let rdotl = am.sqrt() * esine / rl;
        let rvdotl = pl.sqrt() / rl;
        let betal = (1.0 - el2).sqrt();
        let temp = esine / (1.0 + betal);
        let sinu = am / rl * (sineo1 - aynl - axnl * temp);
        let cosu = am / rl * (coseo1 - axnl + aynl * temp);
        let mut su = sinu.atan2(cosu);
        let sin2u = (cosu + cosu) * sinu;
        let cos2u = 1.0 - 2.0 * sinu * sinu;
        let temp = 1.0 / pl;
        let temp1 = 0.5 * J2 * temp;
        let temp2 = temp1 * temp;

        // ---------------- update for short period periodics ----------------
        let mrt = rl * (1.0 - 1.5 * temp2 * betal * self.con41) + 0.5 * temp1 * self.x1mth2 * cos2u;
        su -= 0.25 * temp2 * self.x7thm1 * sin2u;
        let xnode = nodep + 1.5 * temp2 * cosip * sin2u;
        let xinc = xincp + 1.5 * temp2 * cosip * sinip * cos2u;
        let mvt = rdotl - nm * temp1 * self.x1mth2 * sin2u / xke;
        let rvdot = rvdotl + nm * temp1 * (self.x1mth2 * cos2u + 1.5 * self.con41) / xke;

        // ---------------------- orientation vectors -------------------------
        let sinsu = su.sin();
        let cossu = su.cos();
        let snod = xnode.sin();
        let cnod = xnode.cos();
        let sini = xinc.sin();
        let cosi = xinc.cos();
        let xmx = -snod * cosi;
        let xmy = cnod * cosi;
        let ux = xmx * sinsu + cnod * cossu;
        let uy = xmy * sinsu + snod * cossu;
        let uz = sini * sinsu;
        let vx = xmx * cossu - cnod * sinsu;
        let vy = xmy * cossu - snod * sinsu;
        let vz = sini * cossu;

        if mrt < 1.0 {
            return Err("satellite has decayed".to_string());
        }

        let mr = mrt * RADIUSEARTHKM;
        let r = [mr * ux, mr * uy, mr * uz];
        let v = [
            (mvt * ux + rvdot * vx) * vkmpersec,
            (mvt * uy + rvdot * vy) * vkmpersec,
            (mvt * uz + rvdot * vz) * vkmpersec,
        ];
        Ok((r, v))
    }
}

const _: f64 = PI; // silence unused import in case PI is not otherwise used
