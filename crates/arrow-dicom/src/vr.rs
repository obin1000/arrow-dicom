/// Value representation of an element.
///
/// The three `*Or*` variants only occur in implicit VR files, where the
/// dictionary allows two representations and the file does not settle which.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
#[rustfmt::skip]
pub enum Vr {
    Ae, As, At, Cs, Da, Ds, Dt, Fd, Fl, Is, Lo, Lt, Ob, Od, Of, Ol, Ov, Ow,
    Pn, Sh, Sl, Sq, Ss, St, Sv, Tm, Uc, Ui, Ul, Un, Ur, Us, Ut, Uv,
    UsOrSs, ObOrOw, UsOrOw,
}

impl Vr {
    /// Parse the two VR bytes of an explicit VR header.
    #[rustfmt::skip]
    pub fn from_bytes(bytes: [u8; 2]) -> Option<Self> {
        use Vr::*;
        Some(match &bytes {
            b"AE" => Ae, b"AS" => As, b"AT" => At, b"CS" => Cs, b"DA" => Da,
            b"DS" => Ds, b"DT" => Dt, b"FD" => Fd, b"FL" => Fl, b"IS" => Is,
            b"LO" => Lo, b"LT" => Lt, b"OB" => Ob, b"OD" => Od, b"OF" => Of,
            b"OL" => Ol, b"OV" => Ov, b"OW" => Ow, b"PN" => Pn, b"SH" => Sh,
            b"SL" => Sl, b"SQ" => Sq, b"SS" => Ss, b"ST" => St, b"SV" => Sv,
            b"TM" => Tm, b"UC" => Uc, b"UI" => Ui, b"UL" => Ul, b"UN" => Un,
            b"UR" => Ur, b"US" => Us, b"UT" => Ut, b"UV" => Uv,
            _ => return None,
        })
    }

    /// Name as written in the standard, such as `"PN"` or `"US or SS"`.
    #[rustfmt::skip]
    pub fn as_str(self) -> &'static str {
        use Vr::*;
        match self {
            Ae => "AE", As => "AS", At => "AT", Cs => "CS", Da => "DA",
            Ds => "DS", Dt => "DT", Fd => "FD", Fl => "FL", Is => "IS",
            Lo => "LO", Lt => "LT", Ob => "OB", Od => "OD", Of => "OF",
            Ol => "OL", Ov => "OV", Ow => "OW", Pn => "PN", Sh => "SH",
            Sl => "SL", Sq => "SQ", Ss => "SS", St => "ST", Sv => "SV",
            Tm => "TM", Uc => "UC", Ui => "UI", Ul => "UL", Un => "UN",
            Ur => "UR", Us => "US", Ut => "UT", Uv => "UV",
            UsOrSs => "US or SS", ObOrOw => "OB or OW", UsOrOw => "US or OW",
        }
    }

    /// Whether explicit VR headers store this VR's length in 32 bits (PS3.5 7.1.2).
    pub(crate) fn has_long_length(self) -> bool {
        use Vr::*;
        matches!(self, Ob | Od | Of | Ol | Ov | Ow | Sq | Sv | Uc | Un | Ur | Ut | Uv)
    }

    /// Size in bytes of the units affected by byte order. 1 means none.
    pub(crate) fn word_size(self) -> usize {
        use Vr::*;
        match self {
            At | Ow | Ss | Us | UsOrSs | UsOrOw => 2,
            Fl | Of | Ol | Sl | Ul => 4,
            Fd | Od | Ov | Sv | Uv => 8,
            _ => 1,
        }
    }
}

impl From<dicom_core::VR> for Vr {
    fn from(vr: dicom_core::VR) -> Self {
        Self::from_bytes(vr.to_bytes()).unwrap_or(Self::Un)
    }
}
