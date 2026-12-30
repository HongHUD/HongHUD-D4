//! Optional WGC panel work. Output belongs only to the dispatch that produced it.
//! Lost/unsupported resources and overflowing lists leave all CPU readers available.
use super::{buffer, table};
use crate::{
    matcher::{HubLayout, HubTemplates, RectI, SkillTreeMatcher, ViewKind},
    paragon::Field,
    scene::Scene,
    telemetry,
};
use std::sync::Arc;
use windows::{core::Result, Win32::Graphics::Direct3D11::*};

const ANCHOR_LIMIT: usize = 512;
const MAX_PROFILES: usize = 4096;
const PLAN_WORDS: usize = 4 + 4 * ANCHOR_LIMIT;
const MAX_WORDS: usize = if MAX_PROFILES >= PLAN_WORDS {
    MAX_PROFILES
} else {
    PLAN_WORDS
};

#[derive(Clone)]
pub(crate) struct HubPeaks {
    pub(crate) layout: HubLayout,
    pub(crate) templates: HubTemplates,
    pub(crate) scores: Vec<(f32, usize)>,
}

pub(crate) struct Projection {
    pub(crate) field: Field,
    pub(crate) columns: Vec<f32>,
    pub(crate) rows: Vec<f32>,
}

struct Anchors([Option<Vec<(i32, i32)>>; 4]);

enum Panel {
    Hubs(Arc<HubPeaks>),
    Board(Arc<Projection>),
    Plan(Anchors),
}

pub(crate) struct Evidence {
    size: (usize, usize),
    panel: Panel,
}

impl Evidence {
    pub(crate) fn hubs(&self, size: (usize, usize)) -> Option<&Arc<HubPeaks>> {
        match &self.panel {
            Panel::Hubs(peaks) if size == self.size => Some(peaks),
            _ => None,
        }
    }

    pub(crate) fn projection(
        &self,
        size: (usize, usize),
        field: Field,
    ) -> Option<&Arc<Projection>> {
        match &self.panel {
            Panel::Board(profile) if size == self.size && profile.field == field => Some(profile),
            _ => None,
        }
    }

    pub(crate) fn anchors(
        &self,
        size: (usize, usize),
        sidebar: bool,
        gain: i32,
    ) -> Option<&[(i32, i32)]> {
        match &self.panel {
            Panel::Plan(anchors) if size == self.size && matches!(gain, 1 | 2) => {
                anchors.0[usize::from(sidebar) * 2 + gain as usize - 1].as_deref()
            }
            _ => None,
        }
    }
}

enum Task {
    Hubs(ViewKind, HubTemplates),
    Board(Field),
    Plan,
}

enum Pending {
    Hubs(HubLayout, HubTemplates),
    Board(Field, usize, usize),
    Plan,
}

impl Pending {
    fn words(&self) -> usize {
        match self {
            Self::Hubs(layout, templates) => 2 * layout.levels.len() * templates.len(),
            Self::Board(_, w, h) => w + h,
            Self::Plan => PLAN_WORDS,
        }
    }

    fn decode(self, words: &[u32]) -> Option<Panel> {
        if words.len() != self.words() {
            return None;
        }
        match self {
            Self::Board(field, width, height) => {
                let decode = |a: &[u32], samples: usize| {
                    a.iter()
                        .map(|&word| f32::from_bits(word))
                        .map(|v| (0.0..=samples as f32 * 125.).contains(&v).then_some(v))
                        .collect::<Option<Vec<_>>>()
                };
                Some(Panel::Board(Arc::new(Projection {
                    field,
                    columns: decode(&words[..width], height)?,
                    rows: decode(&words[width..], width)?,
                })))
            }
            Self::Hubs(layout, templates) => {
                let mut scores = Vec::with_capacity(words.len() / 2);
                for (i, pair) in words.chunks_exact(2).enumerate() {
                    let level = &layout.levels[i / templates.len()];
                    let score = f32::from_bits(pair[0]);
                    let at = pair[1] as usize;
                    if !score.is_finite()
                        || score.abs() > 1.001
                        || at % level.width + 16 > level.width
                        || at / level.width + 16 > level.height
                    {
                        return None;
                    }
                    scores.push((score, at));
                }
                Some(Panel::Hubs(Arc::new(HubPeaks {
                    layout,
                    templates,
                    scores,
                })))
            }
            Self::Plan => Some(Panel::Plan(Anchors(std::array::from_fn(|i| {
                let count = words[i] as usize;
                if count > ANCHOR_LIMIT {
                    telemetry::count("gpu_warplan_overflow");
                    return None;
                }
                let offset = 4 + i * ANCHOR_LIMIT;
                let mut candidates = Vec::with_capacity(count);
                for &v in &words[offset..offset + count] {
                    let (strength, x, y) = (
                        (v >> 21) as i32,
                        ((v >> 10) & 2047) as i32,
                        (v & 1023) as i32,
                    );
                    if !(1365..2019).contains(&x)
                        || !(300..927).contains(&y)
                        || !(190..=560).contains(&strength)
                    {
                        return None;
                    }
                    candidates.push((strength, x, y));
                }
                Some(crate::warplan::rank_anchors(candidates))
            })))),
        }
    }
}

#[derive(Default)]
pub(crate) struct Probes {
    requested: Option<Task>,
    pending: Option<((usize, usize), Pending)>,
    evidence: Option<Evidence>,
    resources: Option<Resources>,
    failed: bool,
}

impl Probes {
    pub(crate) fn request(&mut self, scene: Scene, matcher: Option<&SkillTreeMatcher>) {
        self.pending = None;
        self.evidence = None;
        self.requested = match scene {
            Scene::SkillTree(view @ (ViewKind::Panel | ViewKind::Fullscreen)) => {
                matcher.map(|m| Task::Hubs(view, m.hub_templates()))
            }
            Scene::Paragon(field) => Some(Task::Board(field)),
            Scene::Warplan => Some(Task::Plan),
            _ => None,
        };
    }

    pub(crate) fn evidence(&self) -> Option<&Evidence> {
        self.evidence.as_ref()
    }

    pub(super) fn dispatch(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        size: (usize, usize),
    ) {
        self.pending = None;
        self.evidence = None;
        let Some(task) = self.requested.take() else {
            return;
        };
        if self.failed || size.1 < 1080 {
            return;
        }
        let _submit = telemetry::span("gpu_panel_submit");
        let start = || -> Result<Option<Pending>> {
            if self.resources.is_none() {
                self.resources = Some(Resources::new(dev)?);
            }
            self.resources.as_mut().unwrap().run(dev, ctx, task, size)
        };
        match start() {
            Ok(Some(result)) => self.pending = Some((size, result)),
            Ok(None) => telemetry::count("gpu_panel_ineligible"),
            Err(error) => {
                self.failed = true;
                self.resources = None;
                telemetry::event(telemetry::Level::Warn, "gpu_panel_fallback", error);
            }
        }
    }

    pub(super) fn read(&mut self, ctx: &ID3D11DeviceContext) {
        self.evidence = None;
        let Some((size, pending)) = self.pending.take() else {
            return;
        };
        let _read = telemetry::span("gpu_panel_read");
        let n = pending.words();
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        let staging = &self.resources.as_ref().unwrap().staging;
        let mut words = [0u32; MAX_WORDS];
        unsafe {
            // The main result was copied after this buffer and has already
            // been read. Never add a separate blocking wait for optional work.
            if ctx
                .Map(
                    staging,
                    0,
                    D3D11_MAP_READ,
                    D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                    Some(&mut mapped),
                )
                .is_err()
            {
                telemetry::count("gpu_panel_map_failed");
                return;
            }
            // prepare() bounds every dispatch to this staging capacity.
            let dst = &mut words[..n];
            std::ptr::copy_nonoverlapping(mapped.pData.cast::<u32>(), dst.as_mut_ptr(), dst.len());
            ctx.Unmap(staging, 0);
        }
        telemetry::bytes("gpu_panel_result", n * 4);
        if let Some(panel) = pending.decode(&words[..n]) {
            self.evidence = Some(Evidence { size, panel });
        } else {
            telemetry::count("gpu_panel_invalid");
        }
    }
}
struct Resources {
    output: ID3D11Buffer,
    uav: ID3D11UnorderedAccessView,
    staging: ID3D11Buffer,
    constants: ID3D11Buffer,
    profiles: Option<(ID3D11ComputeShader, ID3D11ShaderResourceView)>,
    plan: Option<(ID3D11ComputeShader, ID3D11ShaderResourceView)>,
    skills: Option<Hubs>,
}

fn compute(dev: &ID3D11Device, code: &[u8]) -> Result<ID3D11ComputeShader> {
    let mut cs = None;
    unsafe { dev.CreateComputeShader(code, None, Some(&mut cs))? };
    Ok(cs.unwrap())
}

fn output_buffer(
    dev: &ID3D11Device,
    words: usize,
) -> Result<(ID3D11Buffer, ID3D11UnorderedAccessView)> {
    let output = buffer(dev, &vec![0; words], D3D11_BIND_UNORDERED_ACCESS)?;
    let mut view = None;
    unsafe { dev.CreateUnorderedAccessView(&output, None, Some(&mut view))? };
    Ok((output, view.unwrap()))
}

fn valid(roi: RectI, size: (usize, usize)) -> bool {
    roi.x >= 0
        && roi.y >= 0
        && roi.w > 0
        && roi.h > 0
        && roi.x as usize + roi.w as usize <= size.0
        && roi.y as usize + roi.h as usize <= size.1
}

impl Resources {
    fn new(dev: &ID3D11Device) -> Result<Self> {
        let (output, uav) = output_buffer(dev, MAX_WORDS)?;
        Ok(Self {
            output,
            uav,
            staging: buffer(dev, &[0; MAX_WORDS], D3D11_BIND_FLAG(0))?,
            constants: buffer(dev, &[0; 16], D3D11_BIND_CONSTANT_BUFFER)?,
            profiles: None,
            plan: None,
            skills: None,
        })
    }

    fn prepare(
        &mut self,
        dev: &ID3D11Device,
        task: Task,
        size: (usize, usize),
    ) -> Result<Option<(Pending, ID3D11ShaderResourceView)>> {
        let (w, h) = size;
        // Finish every fallible operation before changing the shared D3D context.
        let (pending, data) = match task {
            Task::Board(field) => {
                if !valid(field.clip, size) {
                    return Ok(None);
                }
                let stride = crate::paragon::projection_stride(h);
                let cols = (field.clip.w as usize).div_ceil(stride);
                let rows = (field.clip.h as usize).div_ceil(stride);
                if cols + rows > MAX_PROFILES {
                    return Ok(None);
                }
                if self.profiles.is_none() {
                    let weights: Vec<_> = (0..=765)
                        .map(|i| crate::paragon::profile_light(i).to_bits())
                        .collect();
                    self.profiles = Some((
                        compute(dev, shader!("panelParagon"))?,
                        table(dev, &weights)?,
                    ));
                }
                (
                    Pending::Board(field, cols, rows),
                    self.profiles.as_ref().unwrap().1.clone(),
                )
            }
            Task::Plan => {
                if w < h * 5 / 4 {
                    return Ok(None);
                }
                if self.plan.is_none() {
                    let rays: Vec<_> = crate::warplan::ANCHOR_RAYS
                        .into_iter()
                        .flat_map(|(x, y, u, v)| [x as u32, y as u32, u as u32, v as u32])
                        .collect();
                    self.plan = Some((compute(dev, shader!("panelWarplan"))?, table(dev, &rays)?));
                }
                (Pending::Plan, self.plan.as_ref().unwrap().1.clone())
            }
            Task::Hubs(view, templates) => {
                let layout = HubLayout::new(size, view);
                if !valid(layout.roi, size)
                    || templates.len() == 0
                    || templates.len() > 32
                    || layout.levels.is_empty()
                    || 2 * layout.levels.len() * templates.len() > MAX_WORDS
                {
                    return Ok(None);
                }
                let words = layout.width * layout.height
                    + layout
                        .levels
                        .iter()
                        .map(|s| {
                            let (nx, ny) = s.tiles();
                            s.width * s.height + nx * ny * templates.len() * 2
                        })
                        .max()
                        .unwrap();
                if words > 4 * 1024 * 1024 {
                    return Ok(None);
                }
                if self
                    .skills
                    .as_ref()
                    .is_none_or(|s| s.capacity < words || !s.templates.same(&templates))
                {
                    self.skills = Some(Hubs::new(dev, &templates, words)?);
                }
                (
                    Pending::Hubs(layout, templates),
                    self.skills.as_ref().unwrap().data.clone(),
                )
            }
        };
        Ok(Some((pending, data)))
    }

    fn run(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        task: Task,
        size: (usize, usize),
    ) -> Result<Option<Pending>> {
        let (w, h) = size;
        let Some((pending, data)) = self.prepare(dev, task, size)? else {
            return Ok(None);
        };
        let mut constants = [0u32; 16];
        let set = |c: &[u32; 16]| unsafe {
            ctx.UpdateSubresource(&self.constants, 0, None, c.as_ptr().cast(), 0, 0)
        };
        unsafe {
            ctx.CSSetConstantBuffers(1, Some(&[Some(self.constants.clone())]));
            ctx.CSSetShaderResources(4, Some(&[Some(data)]));
            ctx.CSSetUnorderedAccessViews(6, 1, Some([Some(self.uav.clone())].as_ptr()), None);
            match &pending {
                Pending::Board(field, cols, rows) => {
                    let r = field.clip;
                    let right = (w as f32 * Field::RIGHT).floor() as u32 + 1;
                    let top = (h as f32 * Field::TOP).ceil() as u32;
                    constants[..10].copy_from_slice(&[
                        r.x as u32,
                        r.y as u32,
                        r.w as u32,
                        r.h as u32,
                        *cols as u32,
                        *rows as u32,
                        crate::paragon::projection_stride(h) as u32,
                        u32::from(field.full),
                        right,
                        top,
                    ]);
                    set(&constants);
                    ctx.CSSetShader(&self.profiles.as_ref().unwrap().0, None);
                    ctx.Dispatch((cols + rows).div_ceil(64) as u32, 1, 1);
                }
                Pending::Plan => {
                    constants[4] = ANCHOR_LIMIT as u32;
                    set(&constants);
                    ctx.ClearUnorderedAccessViewUint(&self.uav, &[0; 4]);
                    ctx.CSSetShader(&self.plan.as_ref().unwrap().0, None);
                    ctx.Dispatch(218u32.div_ceil(16), 627u32.div_ceil(8), 2);
                }
                Pending::Hubs(layout, _) => {
                    self.skills.as_ref().unwrap().dispatch(ctx, layout, set);
                }
            }
            ctx.CSSetShaderResources(4, Some(&[None]));
            ctx.CSSetConstantBuffers(1, Some(&[None]));
            ctx.CSSetUnorderedAccessViews(6, 1, Some([None].as_ptr()), None);
            let region = D3D11_BOX {
                left: 0,
                top: 0,
                front: 0,
                right: pending.words() as u32 * 4,
                bottom: 1,
                back: 1,
            };
            ctx.CopySubresourceRegion(&self.staging, 0, 0, 0, 0, &self.output, 0, Some(&region));
        }
        Ok(Some(pending))
    }
}

struct Hubs {
    templates: HubTemplates,
    data: ID3D11ShaderResourceView,
    capacity: usize,
    work: ID3D11UnorderedAccessView,
    gray: ID3D11ComputeShader,
    resize: ID3D11ComputeShader,
    search: ID3D11ComputeShader,
    peaks: ID3D11ComputeShader,
}

impl Hubs {
    fn new(dev: &ID3D11Device, templates: &HubTemplates, capacity: usize) -> Result<Self> {
        Ok(Self {
            templates: templates.clone(),
            data: table(dev, &templates.gpu_data())?,
            capacity,
            work: output_buffer(dev, capacity)?.1,
            gray: compute(dev, shader!("panelGray"))?,
            resize: compute(dev, shader!("panelResize"))?,
            search: compute(dev, shader!("panelSkills"))?,
            peaks: compute(dev, shader!("panelPeaks"))?,
        })
    }

    // One scratch allocation holds the sampled region, one pyramid level,
    // then the per-template tile maxima. Only the final peaks leave the GPU.
    unsafe fn dispatch(
        &self,
        ctx: &ID3D11DeviceContext,
        layout: &HubLayout,
        set: impl Fn(&[u32; 16]),
    ) {
        let r = layout.roi;
        let n = self.templates.len() as u32;
        let (w, h) = (layout.width as u32, layout.height as u32);
        let mut constants = [0u32; 16];
        ctx.CSSetUnorderedAccessViews(7, 1, Some([Some(self.work.clone())].as_ptr()), None);
        constants[..8].copy_from_slice(&[
            r.x as u32,
            r.y as u32,
            r.w as u32,
            r.h as u32,
            w,
            h,
            (r.w as f32 / w as f32).to_bits(),
            (r.h as f32 / h as f32).to_bits(),
        ]);
        set(&constants);
        ctx.CSSetShader(&self.gray, None);
        ctx.Dispatch(w.div_ceil(16), h.div_ceil(16), 1);
        for (i, level) in layout.levels.iter().enumerate() {
            let (nw, nh) = (level.width as u32, level.height as u32);
            let (nx, ny) = level.tiles();
            constants[6..].copy_from_slice(&[
                (w as f32 / nw as f32).to_bits(),
                (h as f32 / nh as f32).to_bits(),
                nw,
                nh,
                level.stride() as u32,
                i as u32 * n * 2,
                w * h,
                w * h + nw * nh,
                nx as u32,
                ny as u32,
            ]);
            set(&constants);
            ctx.CSSetShader(&self.resize, None);
            ctx.Dispatch(nw.div_ceil(16), nh.div_ceil(16), 1);
            ctx.CSSetShader(&self.search, None);
            ctx.Dispatch(nx as u32, ny as u32, n);
            ctx.CSSetShader(&self.peaks, None);
            ctx.Dispatch(n, 1, 1);
        }
        ctx.CSSetUnorderedAccessViews(7, 1, Some([None].as_ptr()), None);
    }
}
