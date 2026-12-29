use super::*;

/// Resampling mode for one axis of `minecraft:upscale`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UpscaleMode {
    NearestNeighbor,
    InterpolateLinear,
    InterpolateCosine,
    InterpolateCubic,
    BSplineCubic,
}

impl UpscaleMode {
    pub const fn samples_before(self) -> i32 {
        match self {
            Self::NearestNeighbor | Self::InterpolateLinear | Self::InterpolateCosine => 0,
            Self::InterpolateCubic | Self::BSplineCubic => 1,
        }
    }

    pub const fn samples_after(self) -> i32 {
        match self {
            Self::NearestNeighbor => 0,
            Self::InterpolateLinear | Self::InterpolateCosine => 1,
            Self::InterpolateCubic | Self::BSplineCubic => 2,
        }
    }

    pub const fn sample_count(self) -> usize {
        (self.samples_before() + 1 + self.samples_after()) as usize
    }

    pub const fn exact_value_on_vertex(self) -> bool {
        !matches!(self, Self::BSplineCubic)
    }
}

/// Per-axis configuration for `minecraft:upscale`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UpscaleAxis {
    pub mode: UpscaleMode,
    pub cell_size: i32,
}

#[derive(Clone, Copy, Debug)]
enum Coefficients {
    Nearest,
    Linear(f32, f32),
    Cubic(f32, f32, f32, f32),
}

impl Coefficients {
    fn compute(mode: UpscaleMode, t: f32) -> Self {
        match mode {
            UpscaleMode::NearestNeighbor => Self::Nearest,
            UpscaleMode::InterpolateLinear => Self::Linear(1.0 - t, t),
            UpscaleMode::InterpolateCosine => {
                let u = -(f32::cos(std::f32::consts::PI * t) - 1.0) / 2.0;
                Self::Linear(1.0 - u, u)
            }
            UpscaleMode::InterpolateCubic => {
                let t2 = t * t;
                let t3 = t2 * t;
                Self::Cubic(
                    -0.5 * t3 + t2 - 0.5 * t,
                    1.5 * t3 - 2.5 * t2 + 1.0,
                    -1.5 * t3 + 2.0 * t2 + 0.5 * t,
                    0.5 * t3 - 0.5 * t2,
                )
            }
            UpscaleMode::BSplineCubic => {
                let om = 1.0 - t;
                let t2 = t * t;
                let t3 = t2 * t;
                Self::Cubic(
                    (om * om * om) / 6.0,
                    (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
                    (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
                    t3 / 6.0,
                )
            }
        }
    }

    fn compute_table(cell_size: i32, mode: UpscaleMode) -> Vec<Self> {
        (0..cell_size)
            .map(|i| Self::compute(mode, i as f32 / cell_size as f32))
            .collect()
    }

    fn multiply(self, values: &[f32], offset: usize, stride: usize) -> f32 {
        match self {
            Self::Nearest => values[offset],
            Self::Linear(c1, c2) => c1 * values[offset] + c2 * values[offset + stride],
            Self::Cubic(c1, c2, c3, c4) => {
                c1 * values[offset]
                    + c2 * values[offset + stride]
                    + c3 * values[offset + 2 * stride]
                    + c4 * values[offset + 3 * stride]
            }
        }
    }

    fn modify_range(self, range: Interval) -> Interval {
        let coeffs: &[f32] = match &self {
            Self::Nearest => &[1.0],
            Self::Linear(c1, c2) => &[*c1, *c2],
            Self::Cubic(c1, c2, c3, c4) => &[*c1, *c2, *c3, *c4],
        };
        let mut acc = Interval::exact(0.0).expect("0.0 is finite");
        for &c in coeffs {
            let term = Interval::exact(c)
                .expect("coefficient is finite")
                .multiply_range(range);
            acc = acc.add_range(term);
        }
        acc
    }
}

/// Computes the output [`Interval`] of an upscale axis over `range`.
pub fn modify_upscale_range(
    range: Interval,
    cell_size: i32,
    mode: UpscaleMode,
) -> Result<Interval, IntervalError> {
    let intervals: Vec<Interval> = Coefficients::compute_table(cell_size, mode)
        .into_iter()
        .map(|c| c.modify_range(range))
        .collect();
    Interval::encapsulating(&intervals)
}

/// Per-axis separable upscaling density sampler matching vanilla 26.4 `UpscaleFunction`.
#[derive(Clone, Debug)]
pub struct UpscaleSampler {
    input: Arc<dyn DensitySampler>,
    axes: [UpscaleAxis; 3],
    coeffs: [Vec<Coefficients>; 3],
    pointwise_input: bool,
    identity: Option<(u64, usize)>,
}

struct CoarseGrid {
    min_cell: [i32; 3],
    max_cell: [i32; 3],
    coarse_sizes: [usize; 3],
    volume: DensityVolume,
}

impl UpscaleSampler {
    pub fn new(
        input: Arc<dyn DensitySampler>,
        axes: [UpscaleAxis; 3],
    ) -> Result<Self, SampleError> {
        for axis in axes {
            if !(1..=64).contains(&axis.cell_size) {
                return Err(DensityError::NonpositiveSteps.into());
            }
        }
        let coeffs = axes.map(|axis| Coefficients::compute_table(axis.cell_size, axis.mode));
        Ok(Self {
            pointwise_input: is_pointwise(&input),
            identity: None,
            input,
            axes,
            coeffs,
        })
    }

    pub fn with_identity(mut self, compiler: u64, function: usize) -> Self {
        self.identity = Some((compiler, function));
        self
    }

    fn coarse_grid(&self, minimum: [i32; 3], maximum: [i32; 3]) -> Result<CoarseGrid, SampleError> {
        let cell_size = self.axes.map(|a| a.cell_size);
        let min_cell: [i32; 3] = std::array::from_fn(|i| minimum[i].div_euclid(cell_size[i]));
        let max_cell: [i32; 3] = std::array::from_fn(|i| maximum[i].div_euclid(cell_size[i]));
        let first_sample: [i32; 3] =
            std::array::from_fn(|i| min_cell[i] - self.axes[i].mode.samples_before());
        let last_sample: [i32; 3] = std::array::from_fn(|i| {
            let trim = i32::from(
                self.axes[i].mode.exact_value_on_vertex()
                    && maximum[i].rem_euclid(cell_size[i]) == 0,
            );
            max_cell[i] + (self.axes[i].mode.samples_after() - trim).max(0)
        });
        let coarse_sizes_i32: [i32; 3] =
            std::array::from_fn(|i| last_sample[i] - first_sample[i] + 1);
        let coarse_sizes: [usize; 3] = coarse_sizes_i32.map(|s| s as usize);
        let coarse_min: [i32; 3] =
            std::array::from_fn(|i| first_sample[i].wrapping_mul(cell_size[i]));
        let volume = DensityVolume::new(coarse_sizes_i32, coarse_min, cell_size)?;
        Ok(CoarseGrid {
            min_cell,
            max_cell,
            coarse_sizes,
            volume,
        })
    }

    fn fill_cell_buf(
        &self,
        samples: &[f32],
        coarse_sizes: [usize; 3],
        cell: [usize; 3],
        cell_buf: &mut [f32; 64],
    ) {
        let sample_counts = self.axes.map(|a| a.mode.sample_count());
        let stride_x = sample_counts[1];
        let stride_z = sample_counts[1] * sample_counts[0];
        for sz in 0..sample_counts[2] {
            let gz = (cell[2] + sz).min(coarse_sizes[2] - 1);
            for sx in 0..sample_counts[0] {
                let gx = (cell[0] + sx).min(coarse_sizes[0] - 1);
                for sy in 0..sample_counts[1] {
                    let gy = (cell[1] + sy).min(coarse_sizes[1] - 1);
                    let src = (gz * coarse_sizes[0] + gx) * coarse_sizes[1] + gy;
                    let dst = sz * stride_z + sx * stride_x + sy;
                    cell_buf[dst] = samples[src];
                }
            }
        }
    }

    fn upscale_point(&self, rem: [usize; 3], buf: &[f32]) -> f32 {
        let count_x = self.axes[0].mode.sample_count();
        let count_y = self.axes[1].mode.sample_count();
        let stride_y = 1;
        let stride_x = count_y;
        let stride_z = count_y * count_x;

        let mut tmp_z = [0.0_f32; 16];
        let cz = self.coeffs[2][rem[2]];
        for (i, slot) in tmp_z[..stride_z].iter_mut().enumerate() {
            *slot = cz.multiply(buf, i, stride_z);
        }

        let mut tmp_x = [0.0_f32; 4];
        let cx = self.coeffs[0][rem[0]];
        for (i, slot) in tmp_x[..stride_x].iter_mut().enumerate() {
            *slot = cx.multiply(&tmp_z[..stride_z], i, stride_x);
        }

        self.coeffs[1][rem[1]].multiply(&tmp_x[..stride_x], 0, stride_y)
    }

    fn sample_unit_volume(
        &self,
        context: &mut SamplerContext,
        output: &mut [f32],
        volume: DensityVolume,
    ) -> Result<(), SampleError> {
        let minimum = volume.minimum();
        let maximum = volume.maximum();
        let sizes = volume.sizes();
        let cell_size = self.axes.map(|a| a.cell_size);
        let grid = self.coarse_grid(minimum, maximum)?;
        let coarse_sizes = grid.coarse_sizes;

        let sample_counts = self.axes.map(|a| a.mode.sample_count());
        let stride_y = 1;
        let stride_x = sample_counts[1];
        let stride_z = sample_counts[1] * sample_counts[0];
        let cell_sample_len = sample_counts[2] * stride_z;
        let all_linear = self
            .axes
            .iter()
            .all(|a| a.mode == UpscaleMode::InterpolateLinear);

        context.with_buffer(grid.volume.size(), |context, samples| {
            sample_coarse_from_lattice(
                context,
                &self.input,
                self.pointwise_input,
                self.identity,
                cell_size,
                samples,
                grid.volume,
            )?;
            let cell_counts: [usize; 3] =
                std::array::from_fn(|i| (grid.max_cell[i] - grid.min_cell[i] + 1) as usize);

            if all_linear {
                return self.fill_unit_linear(
                    output,
                    volume,
                    samples,
                    coarse_sizes,
                    grid.min_cell,
                    cell_counts,
                );
            }

            let mut cell_buf = [0.0_f32; 64];
            let mut tmp_z = [0.0_f32; 16];
            let mut tmp_x = [0.0_f32; 4];

            for cz in 0..cell_counts[2] {
                for cx in 0..cell_counts[0] {
                    for cy in 0..cell_counts[1] {
                        let cell = [cx, cy, cz];
                        self.fill_cell_buf(samples, coarse_sizes, cell, &mut cell_buf);

                        let out: [i32; 3] = std::array::from_fn(|i| {
                            (grid.min_cell[i] + cell[i] as i32) * cell_size[i] - minimum[i]
                        });
                        let lo: [i32; 3] = std::array::from_fn(|i| 0.max(-out[i]));
                        let hi: [i32; 3] = std::array::from_fn(|i| {
                            (cell_size[i] - 1).min(sizes[i] as i32 - 1 - out[i])
                        });

                        for z in lo[2]..=hi[2] {
                            let coeff_z = self.coeffs[2][z as usize];
                            for (i, slot) in tmp_z[..stride_z].iter_mut().enumerate() {
                                *slot = coeff_z.multiply(&cell_buf[..cell_sample_len], i, stride_z);
                            }
                            for x in lo[0]..=hi[0] {
                                let coeff_x = self.coeffs[0][x as usize];
                                for (i, slot) in tmp_x[..stride_x].iter_mut().enumerate() {
                                    *slot = coeff_x.multiply(&tmp_z[..stride_z], i, stride_x);
                                }
                                let base_idx = volume
                                    .index([
                                        (out[0] + x) as usize,
                                        (out[1] + lo[1]) as usize,
                                        (out[2] + z) as usize,
                                    ])
                                    .ok_or(DensityError::VolumeTooLarge)?;
                                for (offset_y, y) in (lo[1]..=hi[1]).enumerate() {
                                    output[base_idx + offset_y] =
                                        self.coeffs[1][y as usize].multiply(
                                            &tmp_x[..stride_x],
                                            0,
                                            stride_y,
                                        );
                                }
                            }
                        }
                    }
                }
            }
            Ok(())
        })
    }

    fn fill_unit_linear(
        &self,
        output: &mut [f32],
        volume: DensityVolume,
        samples: &[f32],
        coarse_sizes: [usize; 3],
        min_cell: [i32; 3],
        cell_counts: [usize; 3],
    ) -> Result<(), SampleError> {
        let minimum = volume.minimum();
        let sizes = volume.sizes();
        let cell_size = self.axes.map(|a| a.cell_size);
        let [coarse_x, coarse_y, coarse_z] = coarse_sizes;

        for cz in 0..cell_counts[2] {
            let gz0 = cz.min(coarse_z - 1);
            let gz1 = (cz + 1).min(coarse_z - 1);
            let out_z = (min_cell[2] + cz as i32) * cell_size[2] - minimum[2];
            let lo_z = 0.max(-out_z);
            let hi_z = (cell_size[2] - 1).min(sizes[2] as i32 - 1 - out_z);
            if hi_z < lo_z {
                continue;
            }
            for cx in 0..cell_counts[0] {
                let gx0 = cx.min(coarse_x - 1);
                let gx1 = (cx + 1).min(coarse_x - 1);
                let out_x = (min_cell[0] + cx as i32) * cell_size[0] - minimum[0];
                let lo_x = 0.max(-out_x);
                let hi_x = (cell_size[0] - 1).min(sizes[0] as i32 - 1 - out_x);
                if hi_x < lo_x {
                    continue;
                }
                let col00 = (gz0 * coarse_x + gx0) * coarse_y;
                let col01 = (gz1 * coarse_x + gx0) * coarse_y;
                let col10 = (gz0 * coarse_x + gx1) * coarse_y;
                let col11 = (gz1 * coarse_x + gx1) * coarse_y;

                for cy in 0..cell_counts[1] {
                    let gy0 = cy.min(coarse_y - 1);
                    let gy1 = (cy + 1).min(coarse_y - 1);
                    let out_y = (min_cell[1] + cy as i32) * cell_size[1] - minimum[1];
                    let lo_y = 0.max(-out_y);
                    let hi_y = (cell_size[1] - 1).min(sizes[1] as i32 - 1 - out_y);
                    if hi_y < lo_y {
                        continue;
                    }
                    let (c000, c001) = (samples[col00 + gy0], samples[col01 + gy0]);
                    let (c010, c011) = (samples[col00 + gy1], samples[col01 + gy1]);
                    let (c100, c101) = (samples[col10 + gy0], samples[col11 + gy0]);
                    let (c110, c111) = (samples[col10 + gy1], samples[col11 + gy1]);

                    let len_y = (hi_y - lo_y + 1) as usize;
                    let cy_coeffs = &self.coeffs[1][lo_y as usize..=hi_y as usize];
                    for z in lo_z..=hi_z {
                        let Coefficients::Linear(cz0, cz1) = self.coeffs[2][z as usize] else {
                            unreachable!("all_linear verified")
                        };
                        let tz00 = cz0 * c000 + cz1 * c001;
                        let tz01 = cz0 * c010 + cz1 * c011;
                        let tz10 = cz0 * c100 + cz1 * c101;
                        let tz11 = cz0 * c110 + cz1 * c111;

                        if hi_x - lo_x == 3 {
                            let start_idx = volume
                                .index([
                                    (out_x + lo_x) as usize,
                                    (out_y + lo_y) as usize,
                                    (out_z + z) as usize,
                                ])
                                .ok_or(DensityError::VolumeTooLarge)?;
                            let mut tx0 = [0.0_f32; 4];
                            let mut tx1 = [0.0_f32; 4];
                            for lane in 0..4 {
                                let Coefficients::Linear(cx0, cx1) =
                                    self.coeffs[0][(lo_x + lane as i32) as usize]
                                else {
                                    unreachable!("all_linear verified")
                                };
                                tx0[lane] = cx0 * tz00 + cx1 * tz10;
                                tx1[lane] = cx0 * tz01 + cx1 * tz11;
                            }
                            let span = output
                                .get_mut(start_idx..start_idx + 3 * sizes[1] + len_y)
                                .ok_or(DensityError::VolumeTooLarge)?;
                            for (offset_y, coeff_y) in cy_coeffs.iter().enumerate() {
                                let Coefficients::Linear(cy0, cy1) = *coeff_y else {
                                    unreachable!("all_linear verified")
                                };
                                for lane in 0..4 {
                                    span[lane * sizes[1] + offset_y] =
                                        cy0 * tx0[lane] + cy1 * tx1[lane];
                                }
                            }
                            continue;
                        }

                        for x in lo_x..=hi_x {
                            let Coefficients::Linear(cx0, cx1) = self.coeffs[0][x as usize] else {
                                unreachable!("all_linear verified")
                            };
                            let tx0 = cx0 * tz00 + cx1 * tz10;
                            let tx1 = cx0 * tz01 + cx1 * tz11;
                            let base_idx = volume
                                .index([
                                    (out_x + x) as usize,
                                    (out_y + lo_y) as usize,
                                    (out_z + z) as usize,
                                ])
                                .ok_or(DensityError::VolumeTooLarge)?;
                            let slice = output
                                .get_mut(base_idx..base_idx + len_y)
                                .ok_or(DensityError::VolumeTooLarge)?;
                            for (slot, coeff_y) in slice.iter_mut().zip(cy_coeffs) {
                                let Coefficients::Linear(cy0, cy1) = *coeff_y else {
                                    unreachable!("all_linear verified")
                                };
                                *slot = cy0 * tx0 + cy1 * tx1;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn sample_strided_volume(
        &self,
        context: &mut SamplerContext,
        output: &mut [f32],
        volume: DensityVolume,
    ) -> Result<(), SampleError> {
        let minimum = volume.minimum();
        let maximum = volume.maximum();
        let sizes = volume.sizes();
        let steps = volume.steps();
        let cell_size = self.axes.map(|a| a.cell_size);
        let grid = self.coarse_grid(minimum, maximum)?;
        let coarse_sizes = grid.coarse_sizes;

        let sample_counts = self.axes.map(|a| a.mode.sample_count());
        let stride_y = 1;
        let stride_x = sample_counts[1];
        let stride_z = sample_counts[1] * sample_counts[0];
        let cell_sample_len = sample_counts[2] * stride_z;

        context.with_buffer(grid.volume.size(), |context, samples| {
            sample_coarse_from_lattice(
                context,
                &self.input,
                self.pointwise_input,
                self.identity,
                cell_size,
                samples,
                grid.volume,
            )?;

            let mut cell_buf = [0.0_f32; 64];
            let mut tmp_z = [0.0_f32; 16];
            let mut tmp_x = [0.0_f32; 4];
            let mut cached_cell = [usize::MAX; 3];
            let mut cached_zx = None;

            for z in 0..sizes[2] {
                let bz = minimum[2].wrapping_add((z as i32).wrapping_mul(steps[2]));
                let cz = (bz.div_euclid(cell_size[2]) - grid.min_cell[2]) as usize;
                let rz = bz.rem_euclid(cell_size[2]) as usize;
                let coeff_z = self.coeffs[2][rz];

                for x in 0..sizes[0] {
                    let bx = minimum[0].wrapping_add((x as i32).wrapping_mul(steps[0]));
                    let cx = (bx.div_euclid(cell_size[0]) - grid.min_cell[0]) as usize;
                    let rx = bx.rem_euclid(cell_size[0]) as usize;
                    let coeff_x = self.coeffs[0][rx];
                    let base_dst = (x + z * sizes[0]) * sizes[1];

                    for y in 0..sizes[1] {
                        let by = minimum[1].wrapping_add((y as i32).wrapping_mul(steps[1]));
                        let cy = (by.div_euclid(cell_size[1]) - grid.min_cell[1]) as usize;
                        let ry = by.rem_euclid(cell_size[1]) as usize;
                        let cell = [cx, cy, cz];
                        if cell != cached_cell {
                            self.fill_cell_buf(samples, coarse_sizes, cell, &mut cell_buf);
                            cached_cell = cell;
                            cached_zx = None;
                        }
                        if cached_zx != Some((rz, rx)) {
                            for (i, slot) in tmp_z[..stride_z].iter_mut().enumerate() {
                                *slot = coeff_z.multiply(&cell_buf[..cell_sample_len], i, stride_z);
                            }
                            for (i, slot) in tmp_x[..stride_x].iter_mut().enumerate() {
                                *slot = coeff_x.multiply(&tmp_z[..stride_z], i, stride_x);
                            }
                            cached_zx = Some((rz, rx));
                        }
                        output[base_dst + y] =
                            self.coeffs[1][ry].multiply(&tmp_x[..stride_x], 0, stride_y);
                    }
                }
            }
            Ok(())
        })
    }
}

impl DensitySampler for UpscaleSampler {
    fn sample_value(
        &self,
        context: &mut SamplerContext,
        position: [i32; 3],
    ) -> Result<f32, SampleError> {
        let cell_size = self.axes.map(|a| a.cell_size);
        let rem: [i32; 3] = std::array::from_fn(|i| position[i].rem_euclid(cell_size[i]));
        if (0..3).all(|i| rem[i] == 0 && self.axes[i].mode.exact_value_on_vertex()) {
            return self.input.sample_value(context, position);
        }
        let sizes = self.axes.map(|a| a.mode.sample_count() as i32);
        let minimum: [i32; 3] = std::array::from_fn(|i| {
            position[i] - rem[i] - self.axes[i].mode.samples_before() * cell_size[i]
        });
        let volume = DensityVolume::new(sizes, minimum, cell_size)?;
        context.with_buffer(volume.size(), |context, buf| {
            self.input.sample_volume(context, buf, volume)?;
            Ok(self.upscale_point(rem.map(|r| r as usize), buf))
        })
    }

    fn sample_volume(
        &self,
        context: &mut SamplerContext,
        output: &mut [f32],
        volume: DensityVolume,
    ) -> Result<(), SampleError> {
        check_buffer(output, volume)?;
        let cell_size = self.axes.map(|a| a.cell_size);
        let minimum = volume.minimum();
        let sizes = volume.sizes();
        let steps = volume.steps();

        let exactly_aligned = (0..3).all(|i| {
            let eff_step = if sizes[i] == 1 { cell_size[i] } else { steps[i] };
            eff_step % cell_size[i] == 0
                && minimum[i].rem_euclid(cell_size[i]) == 0
                && self.axes[i].mode.exact_value_on_vertex()
        });
        if exactly_aligned {
            self.input.sample_volume(context, output, volume)?;
            capture_lattice_samples(
                context,
                self.pointwise_input,
                self.identity,
                cell_size,
                volume,
                output,
            );
            return Ok(());
        }

        if context.sparse {
            return visit(volume, |index, position| {
                output[index] = self.sample_value(context, position)?;
                Ok(())
            });
        }

        if steps == [1, 1, 1] {
            self.sample_unit_volume(context, output, volume)
        } else {
            self.sample_strided_volume(context, output, volume)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct HashInput;
    impl DensitySampler for HashInput {
        fn pointwise_inputs(&self) -> Option<Vec<&Arc<dyn DensitySampler>>> {
            Some(Vec::new())
        }
        fn sample_value(&self, _: &mut SamplerContext, p: [i32; 3]) -> Result<f32, SampleError> {
            let mut h = (p[0] as u32).wrapping_mul(0x9E37_79B1)
                ^ (p[1] as u32).wrapping_mul(0x85EB_CA77)
                ^ (p[2] as u32).wrapping_mul(0xC2B2_AE3D);
            h ^= h >> 15;
            h = h.wrapping_mul(0x2C1B_3C6D);
            h ^= h >> 13;
            Ok((h as f32) * 1e-9 - 2.0)
        }
    }

    #[test]
    fn unit_linear_and_strided_volumes_match_scalar_sampling() {
        let axes = [
            UpscaleAxis {
                mode: UpscaleMode::InterpolateLinear,
                cell_size: 4,
            },
            UpscaleAxis {
                mode: UpscaleMode::InterpolateLinear,
                cell_size: 8,
            },
            UpscaleAxis {
                mode: UpscaleMode::InterpolateLinear,
                cell_size: 4,
            },
        ];
        let sampler = UpscaleSampler::new(Arc::new(HashInput), axes)
            .unwrap()
            .with_identity(1, 42);
        let mut ctx = SamplerContext::default();

        // Full chunk-like aligned unit volume (triggers 4-wide X lane path).
        let unit = DensityVolume::new([16, 24, 16], [0, -16, 0], [1, 1, 1]).unwrap();
        let mut unit_out = vec![0.0_f32; unit.size()];
        sampler.sample_volume(&mut ctx, &mut unit_out, unit).unwrap();
        for z in 0..16 {
            for x in 0..16 {
                for y in 0..24 {
                    let expected = sampler.sample_value(&mut ctx, [x, -16 + y, z]).unwrap();
                    let actual = unit_out[unit.index([x as usize, y as usize, z as usize]).unwrap()];
                    assert_eq!(actual.to_bits(), expected.to_bits());
                }
            }
        }

        // Strided volume with steps not divisible by cell_size (like 16x1x16 sampled at [4,1,4]).
        let surface_axes = [
            UpscaleAxis {
                mode: UpscaleMode::InterpolateLinear,
                cell_size: 16,
            },
            UpscaleAxis {
                mode: UpscaleMode::InterpolateLinear,
                cell_size: 1,
            },
            UpscaleAxis {
                mode: UpscaleMode::InterpolateLinear,
                cell_size: 16,
            },
        ];
        let surface = UpscaleSampler::new(Arc::new(HashInput), surface_axes).unwrap();
        let strided = DensityVolume::new([7, 1, 7], [-4, 0, -4], [4, 1, 4]).unwrap();
        let mut strided_out = vec![0.0_f32; strided.size()];
        surface
            .sample_volume(&mut ctx, &mut strided_out, strided)
            .unwrap();
        for z in 0..7 {
            for x in 0..7 {
                let expected = surface
                    .sample_value(&mut ctx, [-4 + x * 4, 0, -4 + z * 4])
                    .unwrap();
                let actual = strided_out[strided.index([x as usize, 0, z as usize]).unwrap()];
                assert_eq!(actual.to_bits(), expected.to_bits());
            }
        }

        // Lattice capture and reuse.
        let mut cap = SamplerContext::default();
        cap.capture_lattice();
        let coarse = DensityVolume::new([5, 4, 5], [0, -16, 0], [4, 8, 4]).unwrap();
        let mut coarse_out = vec![0.0_f32; coarse.size()];
        sampler
            .sample_volume(&mut cap, &mut coarse_out, coarse)
            .unwrap();
        let lattice = cap.take_lattice_capture();
        assert_eq!(lattice.len(), 1);
        let mut reused_ctx = SamplerContext::default();
        reused_ctx.set_lattice(lattice);
        let mut reused_out = vec![0.0_f32; unit.size()];
        sampler
            .sample_volume(&mut reused_ctx, &mut reused_out, unit)
            .unwrap();
        assert_eq!(
            reused_out.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            unit_out.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        );
    }
}
