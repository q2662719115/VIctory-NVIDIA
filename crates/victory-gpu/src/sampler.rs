//! Samplers as the host describes them, from the console's sampler
//! description (`CreateSamplerX`), which names the hardware's sampler
//! fields. (Immediate samplers in shader code come decoded with the
//! translation.)

use windows::Win32::Graphics::Direct3D12::*;

/// The fields both forms share.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    /// Point 0, bilinear 1, anisotropic point 2, anisotropic bilinear 3.
    mag: u32,
    min: u32,
    /// None 0, point 1, linear 2.
    mip: u32,
    /// Plain 0, minimum 1, maximum 2.
    mode: u32,
    /// Host address modes.
    address: [u32; 3],
    anisotropy: u32,
    /// Host comparison function.
    compare: u32,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
    border: [f32; 4],
}

/// Sharper textures than the console's, asked for on the host (both off by
/// default, and then every sampler is the console's to the bit):
///
/// - `VICTORY_ANISO=2..16`: samplers that filter linearly in all of
///   minification, magnification and mips (not comparison or min/max ones)
///   filter anisotropically, with at least that much anisotropy. The console
///   asks for little or none on many surfaces seen at a slant (roads,
///   floors), which then blur a few metres away at 1440p and 4K.
/// - `VICTORY_MIP_BIAS=<lod>` (say `-0.5`): added to the LOD bias of every
///   sampler with mips, so that a sharper level is chosen (what an upscaler
///   wants: the title picks its levels for the lower render resolution).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tune {
    pub(crate) aniso: u32,
    pub(crate) bias: f32,
}

impl Tune {
    pub(crate) const NONE: Tune = Tune {
        aniso: 0,
        bias: 0.0,
    };

    fn parse(aniso: Option<&str>, bias: Option<&str>) -> Tune {
        let aniso = aniso
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|&n| n >= 2)
            .map_or(0, |n| n.min(16));
        let bias = bias
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|b| b.is_finite())
            .map_or(0.0, |b| {
                b.clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX)
            });
        Tune { aniso, bias }
    }

    /// The switches of this process, read once.
    pub(crate) fn env() -> Tune {
        static TUNE: std::sync::OnceLock<Tune> = std::sync::OnceLock::new();
        *TUNE.get_or_init(|| {
            let var = |n: &str| std::env::var(n).ok();
            let tune = Tune::parse(
                var("VICTORY_ANISO").as_deref(),
                var("VICTORY_MIP_BIAS").as_deref(),
            );
            if tune != Tune::NONE {
                tracing::info!(
                    aniso = tune.aniso,
                    mip_bias = tune.bias,
                    "samplers sharpened on the host"
                );
            }
            tune
        })
    }

    /// A host sampler's filter, LOD bias and anisotropy with the switches:
    /// `filter` is the D3D12 filter, `min_lod`/`max_lod` its LOD range (a
    /// sampler with mips has a range).
    pub(crate) fn apply(
        self,
        filter: u32,
        bias: f32,
        anisotropy: u32,
        min_lod: f32,
        max_lod: f32,
    ) -> (u32, f32, u32) {
        let mipped = max_lod > min_lod;
        let (mut filter, mut bias, mut anisotropy) = (filter, bias, anisotropy);
        // MIN_MAG_MIP_LINEAR or ANISOTROPIC, plain reduction.
        if mipped && self.aniso >= 2 && (filter == 0x15 || filter == 0x55) {
            let had = if filter == 0x55 { anisotropy } else { 1 };
            filter = 0x55;
            anisotropy = had.max(self.aniso).min(16);
        }
        if mipped && self.bias != 0.0 {
            let base = if bias.is_nan() { 0.0 } else { bias };
            bias = (base + self.bias).clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX);
        }
        (filter, bias, anisotropy)
    }
}

impl Fields {
    fn host(&self) -> D3D12_SAMPLER_DESC {
        self.host_with(Tune::env())
    }

    fn host_with(&self, tune: Tune) -> D3D12_SAMPLER_DESC {
        let mut d = self.console_host();
        let (filter, bias, anisotropy) = tune.apply(
            d.Filter.0 as u32,
            d.MipLODBias,
            d.MaxAnisotropy,
            d.MinLOD,
            d.MaxLOD,
        );
        d.Filter = D3D12_FILTER(filter as i32);
        d.MipLODBias = bias;
        d.MaxAnisotropy = anisotropy;
        d
    }

    fn console_host(&self) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        let aniso = self.mag >= 2 || self.min >= 2;
        // The console compares when the instruction says so, with the
        // sampler's function; the host needs a comparison sampler for that.
        // A sampler given a real test (less ... greater-or-equal) is one;
        // never, always and none are plain samplers.
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            0x55
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        let min_lod = finite_lod(self.min_lod, 0.0);
        // Without a mip filter the console clamps sampling to `min_lod`.
        let max_lod = if self.mip == 0 {
            min_lod
        } else {
            finite_lod(self.max_lod, min_lod).max(min_lod)
        };
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER((reduction << 7 | filter) as i32),
            AddressU: address_mode(self.address[0]),
            AddressV: address_mode(self.address[1]),
            AddressW: address_mode(self.address[2]),
            MipLODBias: if self.bias.is_nan() {
                0.0
            } else {
                self.bias
                    .clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX)
            },
            MaxAnisotropy: if aniso {
                self.anisotropy.clamp(1, 16)
            } else {
                1
            },
            ComparisonFunc: if reduction == 1 {
                D3D12_COMPARISON_FUNC(self.compare as i32)
            } else {
                D3D12_COMPARISON_FUNC_NEVER
            },
            BorderColor: self.border,
            MinLOD: min_lod,
            MaxLOD: max_lod,
        }
    }
}

/// Maps a console address mode (`1..=5`) to host D3D12, falling back to `CLAMP`.
fn address_mode(mode: u32) -> D3D12_TEXTURE_ADDRESS_MODE {
    match mode {
        1..=5 => D3D12_TEXTURE_ADDRESS_MODE(mode as i32),
        _ => D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
    }
}

/// Sanitizes an LOD bound for D3D12, substituting `fallback` for `NaN` and clamping infinities.
fn finite_lod(value: f32, fallback: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(-D3D12_FLOAT32_MAX, D3D12_FLOAT32_MAX)
    }
}

/// The console's sampler description (27 words): flags, magnification,
/// minification, mip and depth filters, filter mode, three address modes,
/// minimum and maximum LOD, LOD bias, secondary bias, anisotropy, its bias
/// and threshold, comparison, border color, then tuning words.
pub(crate) fn console(words: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    let f = |i: usize| f32::from_bits(words[i]);
    Fields {
        mag: words[1],
        min: words[2],
        mip: words[3],
        mode: words[5],
        address: [words[6], words[7], words[8]],
        min_lod: f(9),
        max_lod: f(10),
        bias: f(11),
        anisotropy: words[13],
        compare: words[16],
        border: [f(17), f(18), f(19), f(20)],
    }
    .host()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_descriptions_decode() {
        let mut w = [0u32; 27];
        w[1] = 1; // bilinear magnification
        w[2] = 0; // point minification
        w[3] = 2; // linear mips
        w[6..9].copy_from_slice(&[3, 3, 3]);
        w[10] = 1000.0f32.to_bits();
        let d = console(&w);
        assert_eq!(d.Filter.0, 0x5, "min point, mag and mip linear");
        assert_eq!(d.AddressW, D3D12_TEXTURE_ADDRESS_MODE_CLAMP);
        assert_eq!(d.MaxLOD, 1000.0);
        // A less-or-equal test makes a comparison sampler; never does not.
        w[16] = 4;
        assert_eq!(console(&w).Filter.0, 0x85);
        assert_eq!(console(&w).ComparisonFunc, D3D12_COMPARISON_FUNC_LESS_EQUAL);
        w[16] = 1;
        assert_eq!(console(&w).Filter.0, 0x5);
    }

    #[test]
    fn mip_none_clamps_to_min_lod_and_inverted_lod_range_clamps() {
        let mut w = [0u32; 27];
        w[3] = 0; // mip none
        w[9] = 3.0f32.to_bits();
        w[10] = 8.0f32.to_bits();
        let d = console(&w);
        assert_eq!((d.MinLOD, d.MaxLOD), (3.0, 3.0));

        w[9] = f32::NAN.to_bits();
        w[10] = 8.0f32.to_bits();
        let d = console(&w);
        assert_eq!((d.MinLOD, d.MaxLOD), (0.0, 0.0));

        w[9] = f32::INFINITY.to_bits();
        w[10] = 8.0f32.to_bits();
        let d = console(&w);
        assert_eq!((d.MinLOD, d.MaxLOD), (D3D12_FLOAT32_MAX, D3D12_FLOAT32_MAX));

        w[3] = 2; // linear mips
        w[9] = 4.0f32.to_bits();
        w[10] = 1.0f32.to_bits();
        let d = console(&w);
        assert_eq!((d.MinLOD, d.MaxLOD), (4.0, 4.0));

        w[9] = f32::NAN.to_bits();
        w[10] = f32::INFINITY.to_bits();
        let d = console(&w);
        assert_eq!((d.MinLOD, d.MaxLOD), (0.0, D3D12_FLOAT32_MAX));

        w[9] = 2.5f32.to_bits();
        w[10] = f32::NAN.to_bits();
        let d = console(&w);
        assert_eq!((d.MinLOD, d.MaxLOD), (2.5, 2.5));

        w[9] = f32::NEG_INFINITY.to_bits();
        w[10] = f32::NEG_INFINITY.to_bits();
        let d = console(&w);
        assert_eq!(
            (d.MinLOD, d.MaxLOD),
            (-D3D12_FLOAT32_MAX, -D3D12_FLOAT32_MAX)
        );
    }

    #[test]
    fn bias_address_and_comparison_stay_in_host_bounds() {
        let mut w = [0u32; 27];
        w[6..9].copy_from_slice(&[0, 6, 3]);
        w[11] = 24.0f32.to_bits();
        w[16] = 99;
        let d = console(&w);
        assert_eq!(d.MipLODBias, D3D12_MIP_LOD_BIAS_MAX);
        assert_eq!(
            [d.AddressU, d.AddressV, d.AddressW],
            [D3D12_TEXTURE_ADDRESS_MODE_CLAMP; 3]
        );
        assert_eq!(d.ComparisonFunc, D3D12_COMPARISON_FUNC_NEVER);

        w[11] = (-24.0f32).to_bits();
        w[5] = 1; // minimum reduction
        w[16] = 4; // less-or-equal, ignored when reduction != 1
        let d = console(&w);
        assert_eq!(d.MipLODBias, D3D12_MIP_LOD_BIAS_MIN);
        assert_eq!(d.ComparisonFunc, D3D12_COMPARISON_FUNC_NEVER);

        w[11] = f32::NAN.to_bits();
        w[5] = 0; // plain mode, reduction == 1 from compare == 4
        w[6..9].copy_from_slice(&[1, 4, 5]);
        w[16] = 4;
        let d = console(&w);
        assert_eq!(d.MipLODBias, 0.0);
        assert_eq!(
            [d.AddressU, d.AddressV, d.AddressW],
            [
                D3D12_TEXTURE_ADDRESS_MODE_WRAP,
                D3D12_TEXTURE_ADDRESS_MODE_BORDER,
                D3D12_TEXTURE_ADDRESS_MODE_MIRROR_ONCE,
            ]
        );
        assert_eq!(d.ComparisonFunc, D3D12_COMPARISON_FUNC_LESS_EQUAL);
    }

    fn trilinear() -> Fields {
        Fields {
            mag: 1,
            min: 1,
            mip: 2,
            mode: 0,
            address: [1, 1, 1],
            anisotropy: 0,
            compare: 0,
            min_lod: 0.0,
            max_lod: 13.0,
            bias: -0.25,
            border: [0.0; 4],
        }
    }

    fn same(a: &D3D12_SAMPLER_DESC, b: &D3D12_SAMPLER_DESC) -> bool {
        a.Filter == b.Filter
            && a.MipLODBias.to_bits() == b.MipLODBias.to_bits()
            && a.MaxAnisotropy == b.MaxAnisotropy
            && a.MinLOD.to_bits() == b.MinLOD.to_bits()
            && a.MaxLOD.to_bits() == b.MaxLOD.to_bits()
            && a.ComparisonFunc == b.ComparisonFunc
            && [a.AddressU, a.AddressV, a.AddressW] == [b.AddressU, b.AddressV, b.AddressW]
    }

    #[test]
    fn untuned_samplers_are_bit_identical() {
        let mut f = trilinear();
        for (mag, min, mip, compare, bias) in [
            (1, 1, 2, 0, -0.25),
            (0, 0, 1, 0, -0.0),
            (3, 3, 2, 0, 0.5),
            (1, 1, 2, 4, 0.0),
            (1, 0, 0, 0, f32::NAN),
        ] {
            f.mag = mag;
            f.min = min;
            f.mip = mip;
            f.compare = compare;
            f.bias = bias;
            assert!(same(&f.console_host(), &f.host_with(Tune::NONE)), "{f:?}");
        }
        // -0.0 keeps its sign: nothing is added when no bias is asked.
        f = trilinear();
        f.bias = -0.0;
        assert_eq!(
            f.host_with(Tune::NONE).MipLODBias.to_bits(),
            (-0.0f32).to_bits()
        );
    }

    #[test]
    fn aniso_applies_to_linear_mipped_samplers_only() {
        let tune = Tune {
            aniso: 16,
            bias: 0.0,
        };
        let d = trilinear().host_with(tune);
        assert_eq!((d.Filter.0, d.MaxAnisotropy), (0x55, 16));
        // The console's own anisotropy stays where it is higher than asked.
        let mut f = trilinear();
        f.mag = 3;
        f.anisotropy = 16;
        assert_eq!(
            f.host_with(Tune {
                aniso: 8,
                bias: 0.0
            })
            .MaxAnisotropy,
            16
        );
        f.anisotropy = 4;
        assert_eq!(
            f.host_with(Tune {
                aniso: 8,
                bias: 0.0
            })
            .MaxAnisotropy,
            8
        );
        // Point, point mips, no mips, comparison and min/max stay.
        let mut point = trilinear();
        point.mag = 0;
        point.min = 0;
        let mut point_mip = trilinear();
        point_mip.mip = 1;
        let mut flat = trilinear();
        flat.mip = 0;
        let mut compare = trilinear();
        compare.compare = 4;
        let mut minimum = trilinear();
        minimum.mode = 1;
        for f in [point, point_mip, flat, compare, minimum] {
            assert!(same(&f.console_host(), &f.host_with(tune)), "{f:?}");
        }
    }

    #[test]
    fn bias_adds_to_mipped_samplers_and_clamps() {
        let tune = Tune {
            aniso: 0,
            bias: -0.5,
        };
        assert_eq!(trilinear().host_with(tune).MipLODBias, -0.75);
        let mut point_mip = trilinear();
        point_mip.mag = 0;
        point_mip.min = 0;
        point_mip.mip = 1;
        assert_eq!(point_mip.host_with(tune).MipLODBias, -0.75);
        let mut flat = trilinear();
        flat.mip = 0;
        assert_eq!(flat.host_with(tune).MipLODBias, -0.25);
        let mut low = trilinear();
        low.bias = -16.0;
        assert_eq!(low.host_with(tune).MipLODBias, D3D12_MIP_LOD_BIAS_MIN);
        let mut nan = trilinear();
        nan.bias = f32::NAN;
        assert_eq!(nan.host_with(tune).MipLODBias, -0.5);
    }

    #[test]
    fn switches_read_from_text() {
        assert_eq!(Tune::parse(None, None), Tune::NONE);
        assert_eq!(
            Tune::parse(Some("16"), Some("-0.58")),
            Tune {
                aniso: 16,
                bias: -0.58
            }
        );
        assert_eq!(Tune::parse(Some("64"), None).aniso, 16);
        assert_eq!(Tune::parse(Some("1"), Some("x")), Tune::NONE);
        assert_eq!(Tune::parse(Some("0"), Some("nan")), Tune::NONE);
    }
}
