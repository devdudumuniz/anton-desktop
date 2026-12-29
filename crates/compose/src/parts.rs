//! Small things that move on top of painted content. The compositor runs all of them; once
//! started they cost the program nothing. Sizes are physical pixels.
use crate::gfx::{Gfx, Layer};
use crate::glass::{fade, go, put, span, ui_color};
use crate::painter::TextStyle;
use smooth_motion::Spring;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn v3(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}

/// Move a visual to a place, on a spring or at once.
pub fn glide(v: &impl Interface, x: f32, y: f32, on: Option<Spring>) -> Result<()> {
    let v: Visual = v.cast()?;
    match on {
        Some(s) => {
            go(&v, h!("Offset.X"), None, x, Some(s), Duration::ZERO)?;
            go(&v, h!("Offset.Y"), None, y, Some(s), Duration::ZERO)
        }
        None => {
            v.SetOffset(v3(x, y))?;
            put(&v, h!("Offset.X"), x)?;
            put(&v, h!("Offset.Y"), y)
        }
    }
}

/// A rounded outline or highlight that glides from place to place.
pub struct Frame {
    pub visual: ShapeVisual,
    geo: CompositionRoundedRectangleGeometry,
    shape: CompositionSpriteShape,
    line: f32,
    at: Cell<Option<Rect>>,
}

impl Frame {
    /// `line`: thickness of the outline; 0 for a filled highlight.
    pub fn new(gfx: &Gfx, area: (f32, f32), line: f32, col: Color) -> Result<Frame> {
        let c = &gfx.compositor;
        let visual = c.CreateShapeVisual()?;
        visual.SetSize(v2(area.0, area.1))?;
        visual.SetOpacity(0.0)?;
        let geo = c.CreateRoundedRectangleGeometry()?;
        let shape = c.CreateSpriteShapeWithGeometry(&geo)?;
        if line > 0.0 {
            shape.SetStrokeThickness(line)?;
        }
        visual.Shapes()?.Append(&shape)?;
        let f = Frame { visual, geo, shape, line, at: Cell::new(None) };
        f.color(gfx, col)?;
        Ok(f)
    }
    pub fn color(&self, gfx: &Gfx, col: Color) -> Result<()> {
        let b = gfx.compositor.CreateColorBrushWithColor(ui_color(col))?;
        if self.line > 0.0 {
            self.shape.SetStrokeBrush(&b)
        } else {
            self.shape.SetFillBrush(&b)
        }
    }
    pub fn at(&self) -> Option<Rect> {
        self.at.get()
    }
    /// Glides when it is already showing, otherwise appears in place.
    pub fn go(&self, r: Rect, radius: f32, on: Option<Spring>, time: Duration) -> Result<()> {
        let was = self.at.replace(Some(r));
        if was == Some(r) {
            return Ok(());
        }
        let i = self.line / 2.0;
        let a = r.inset(i, i);
        let q = (radius - i).max(0.0).min(a.w / 2.0).min(a.h / 2.0);
        self.geo.SetCornerRadius(v2(q, q))?;
        match on.filter(|_| was.is_some()) {
            Some(k) => self.shape_to(a, k)?,
            None => {
                self.geo.SetOffset(v2(a.x, a.y))?;
                self.geo.SetSize(v2(a.w, a.h))?;
                Self::parts(a).into_iter().try_for_each(|(n, v)| put(&self.geo, n, v))?;
            }
        }
        if was.is_none() {
            fade(&self.visual, None, 1.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
    fn shape_to(&self, a: Rect, on: Spring) -> Result<()> {
        Self::parts(a).into_iter().try_for_each(|(n, v)| go(&self.geo, n, None, v, Some(on), Duration::ZERO))
    }
    fn parts(a: Rect) -> [(&'static HSTRING, f32); 4] {
        [(h!("Offset.X"), a.x), (h!("Offset.Y"), a.y), (h!("Size.X"), a.w), (h!("Size.Y"), a.h)]
    }
    /// Draw in by `by` under a finger, and out again with 0.
    pub fn squeeze(&self, by: f32, on: Option<Spring>) -> Result<()> {
        let i = self.line / 2.0 + by;
        match (self.at.get(), on) {
            (Some(r), Some(s)) => self.shape_to(r.inset(i, i), s),
            _ => Ok(()),
        }
    }
    pub fn hide(&self, time: Duration) -> Result<()> {
        if self.at.take().is_some() {
            fade(&self.visual, None, 0.0, time, Duration::ZERO)?;
        }
        Ok(())
    }
}

/// A particle sphere with mirrored audio envelopes. Paths are calculated once;
/// Windows owns every frame after that. Wide bounds add discreet lateral waves;
/// square bounds retain the sphere-only layout for existing callers.
/// Modes: idle, listening, understanding, processing, executing, responding, error,
/// disabled, waiting for a decision. Audio is accepted only while listening/responding.
/// The caller supplies the colour and real audio level; this object never opens a microphone.
pub struct Orb {
    pub visual: ContainerVisual,
    cloud: ContainerVisual,
    waves: ContainerVisual,
    brush: CompositionColorBrush,
    props: CompositionPropertySet,
    audio_attack: ScalarKeyFrameAnimation,
    audio_release: ScalarKeyFrameAnimation,
    audio_ease: CompositionEasingFunction,
    particles: Vec<OrbParticle>,
    color: Color,
    mode: u8,
    reduced: bool,
    paused: bool,
    hovered: bool,
    running: bool,
    level: f32,
}

struct OrbParticle {
    visual: ShapeVisual,
    path: Vector3KeyFrameAnimation,
    depth: ScalarKeyFrameAnimation,
    at: Vector3,
    opacity: f32,
}

impl Orb {
    /// Size is in physical pixels. The outer visual's offset belongs to the caller.
    /// Starts disabled, without an animation, until `set` receives an enabled state.
    pub fn new(gfx: &Gfx, width: f32, height: f32) -> Result<Self> {
        let c = &gfx.compositor;
        let (w, h) = (width.max(1.0), height.max(1.0));
        let visual = c.CreateContainerVisual()?;
        visual.SetSize(v2(w, h))?;
        let cloud = c.CreateContainerVisual()?;
        cloud.SetSize(v2(w, h))?;
        cloud.SetCenterPoint(v3(w / 2.0, h / 2.0))?;
        let brush = c.CreateColorBrushWithColor(ui_color(Color::WHITE))?;
        // Very low-opacity, retained circles soften the illumination without
        // a blur surface, raster redraw or an opaque hover background.
        for (size, alpha) in [(0.98, 0.012), (0.84, 0.018), (0.68, 0.024)] {
            let diameter = w.min(h) * size;
            let halo = c.CreateShapeVisual()?;
            halo.SetSize(v2(diameter, diameter))?;
            halo.SetOffset(v3((w - diameter) / 2.0, (h - diameter) / 2.0))?;
            halo.SetOpacity(alpha)?;
            let circle = c.CreateRoundedRectangleGeometry()?;
            circle.SetSize(v2(diameter, diameter))?;
            circle.SetCornerRadius(v2(diameter / 2.0, diameter / 2.0))?;
            let fill = c.CreateSpriteShapeWithGeometry(&circle)?;
            fill.SetFillBrush(&brush)?;
            halo.Shapes()?.Append(&fill)?;
            visual.Children()?.InsertAtTop(&halo)?;
        }
        visual.Children()?.InsertAtTop(&cloud)?;
        let props = c.CreatePropertySet()?;
        for name in [h!("pulse"), h!("level"), h!("hover")] {
            props.InsertScalar(name, 0.0)?;
        }
        let expression = c.CreateExpressionAnimationWithExpression(h!("Vector3(1 + p.pulse + p.level * 0.12 + p.hover * 0.08, 1 + p.pulse + p.level * 0.12 + p.hover * 0.08, 1)"))?;
        expression.SetReferenceParameter(h!("p"), &props)?;
        cloud.StartAnimation(h!("Scale"), &expression)?;

        let waves = c.CreateContainerVisual()?;
        waves.SetSize(v2(w, h))?;
        // These are amplitude envelopes, not an invented frequency spectrum.
        // Fixed mirrored weights shape the silhouette; their sole moving input
        // is the same real microphone/TTS level used by the particle sphere.
        // At zero level the bars collapse to discreet, stationary marks.
        if w >= h * 2.0 {
            let bar_width = (h * 0.05).max(1.0);
            let bar_height = h * 0.64;
            let side_width = (w - h) / 2.0 - h * 0.16;
            let weights = [0.12_f32, 0.22, 0.40, 0.66, 0.90, 1.0, 0.86, 0.64, 0.42];
            let step = (side_width - bar_width) / (weights.len() - 1) as f32;
            let geometry = c.CreateRoundedRectangleGeometry()?;
            geometry.SetSize(v2(bar_width, bar_height))?;
            geometry.SetCornerRadius(v2(bar_width / 2.0, bar_width / 2.0))?;
            for (index, weight) in weights.into_iter().enumerate() {
                for mirrored in [false, true] {
                    let bar = c.CreateShapeVisual()?;
                    bar.SetSize(v2(bar_width, bar_height))?;
                    bar.SetCenterPoint(v3(bar_width / 2.0, bar_height / 2.0))?;
                    let x = h * 0.08 + index as f32 * step;
                    let x = if mirrored { w - x - bar_width } else { x };
                    bar.SetOffset(v3(x, (h - bar_height) / 2.0))?;
                    bar.SetOpacity(0.35 + weight * 0.55)?;
                    let shape = c.CreateSpriteShapeWithGeometry(&geometry)?;
                    shape.SetFillBrush(&brush)?;
                    bar.Shapes()?.Append(&shape)?;
                    let height = c.CreateExpressionAnimationWithExpression(h!("Vector3(1, baseHeight + p.level * gain, 1)"))?;
                    height.SetReferenceParameter(h!("p"), &props)?;
                    let floor = bar_width / bar_height;
                    height.SetScalarParameter(h!("baseHeight"), floor)?;
                    height.SetScalarParameter(h!("gain"), (1.0 - floor) * weight)?;
                    bar.StartAnimation(h!("Scale"), &height)?;
                    waves.Children()?.InsertAtTop(&bar)?;
                }
            }
        }
        waves.SetOpacity(0.16)?;
        visual.Children()?.InsertAtTop(&waves)?;

        // One shared circle geometry and brush; each particle owns only its visual and paths.
        let dot = (w.min(h) * 0.035).max(0.8);
        let geo = c.CreateRoundedRectangleGeometry()?;
        geo.SetSize(v2(dot, dot))?;
        geo.SetCornerRadius(v2(dot / 2.0, dot / 2.0))?;
        let linear = c.CreateLinearEasingFunction()?;
        // Reuse the two envelopes for every real audio sample instead of allocating
        // a keyframe animation at the capture/output frequency.
        let audio_ease: CompositionEasingFunction = linear.cast()?;
        let audio_attack = c.CreateScalarKeyFrameAnimation()?;
        audio_attack.InsertKeyFrameWithEasingFunction(1.0, 0.0, &audio_ease)?;
        audio_attack.SetDuration(span(Duration::from_millis(35)))?;
        let audio_release = c.CreateScalarKeyFrameAnimation()?;
        audio_release.InsertKeyFrameWithEasingFunction(1.0, 0.0, &audio_ease)?;
        audio_release.SetDuration(span(Duration::from_millis(140)))?;
        const PARTICLES: usize = 128;
        let mut particles = Vec::with_capacity(PARTICLES);
        let radius = w.min(h) * 0.41;
        for i in 0..PARTICLES {
            let particle = c.CreateShapeVisual()?;
            particle.SetSize(v2(dot, dot))?;
            let shape = c.CreateSpriteShapeWithGeometry(&geo)?;
            shape.SetFillBrush(&brush)?;
            particle.Shapes()?.Append(&shape)?;
            let path = c.CreateVector3KeyFrameAnimation()?;
            let depth = c.CreateScalarKeyFrameAnimation()?;
            let (mut at, mut opacity) = (v3(0.0, 0.0), 1.0);
            // Fibonacci latitude gives even density without random allocations or state.
            let latitude = 1.0 - 2.0 * (i as f32 + 0.5) / PARTICLES as f32;
            let ring = (1.0 - latitude * latitude).sqrt();
            let angle = i as f32 * 2.399_963_1;
            for step in 0..=32 {
                let t = step as f32 / 32.0;
                let phase = t * std::f32::consts::TAU;
                let (x, z) = (ring * (angle + phase).cos(), ring * (angle + phase).sin());
                let tilt = phase.sin() * 0.24;
                let (y, z) = (latitude * tilt.cos() - z * tilt.sin(), latitude * tilt.sin() + z * tilt.cos());
                let perspective = (1.0 + z * 0.12) * (1.0 + (phase * 2.0 + angle).sin() * 0.025);
                let offset = v3(w / 2.0 + x * radius * perspective - dot / 2.0, h / 2.0 + y * radius * perspective - dot / 2.0);
                let alpha = 0.23 + (z + 1.0) * 0.36;
                if step == 0 {
                    at = offset;
                    opacity = alpha;
                }
                path.InsertKeyFrameWithEasingFunction(t, offset, &linear)?;
                depth.InsertKeyFrameWithEasingFunction(t, alpha, &linear)?;
            }
            path.SetDuration(span(Duration::from_secs(18)))?;
            path.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
            depth.SetDuration(span(Duration::from_secs(18)))?;
            depth.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
            particle.SetOffset(at)?;
            particle.SetOpacity(opacity)?;
            cloud.Children()?.InsertAtTop(&particle)?;
            particles.push(OrbParticle { visual: particle, path, depth, at, opacity });
        }
        cloud.SetOpacity(0.38)?;
        Ok(Self { visual, cloud, waves, brush, props, audio_attack, audio_release, audio_ease, particles, color: Color::WHITE, mode: 7, reduced: false, paused: false, hovered: false, running: false, level: 0.0 })
    }

    /// State changes and bounded audio samples only. Repeated equal values do no compositor work.
    pub fn set(&mut self, mode: u8, color: Color, reduced: bool, level: f32) -> Result<()> {
        let mode = if mode <= 8 { mode } else { 7 };
        let level = if !matches!(mode, 1 | 5) || reduced || self.paused || !level.is_finite() {
            0.0
        } else {
            // Suppress the noise floor and insignificant changes, retaining a final zero.
            let level = level.clamp(0.0, 1.0);
            if level < 0.015 { 0.0 } else { (level * 64.0).round() / 64.0 }
        };
        if self.color != color {
            self.brush.SetColor(ui_color(color))?;
            self.color = color;
        }
        let changed = self.mode != mode || self.reduced != reduced;
        let level_changed = self.level != level;
        let rising = level > self.level;
        self.mode = mode;
        self.reduced = reduced;
        self.level = level;
        if changed {
            self.sync()?;
        } else if level_changed {
            self.audio(level, rising)?;
        }
        Ok(())
    }

    /// A real audio event may update only its current listening/responding mode.
    /// Keep the compositor's reduced-motion and pause state instead of resetting
    /// either flag at the capture/output event frequency.
    pub fn audio_level(&mut self, mode: u8, level: f32) -> Result<()> {
        if mode != self.mode || !matches!(mode, 1 | 5) { return Ok(()); }
        self.set(self.mode, self.color, self.reduced, level)
    }

    /// Pointer feedback runs on Composition; no raster repaint or frame callback.
    pub fn hover(&mut self, on: bool) -> Result<()> {
        if self.hovered != on {
            self.hovered = on;
            self.scalar(h!("hover"), if on && self.mode != 7 { 1.0 } else { 0.0 }, Duration::from_millis(180))?;
        }
        Ok(())
    }

    /// The shell must pause the orb when the bar is hidden or its display is not active.
    pub fn paused(&mut self, on: bool) -> Result<()> {
        if self.paused != on {
            self.paused = on;
            if on { self.level = 0.0; }
            self.sync()?;
        }
        Ok(())
    }

    fn scalar(&self, name: &HSTRING, value: f32, time: Duration) -> Result<()> {
        if self.reduced || self.paused || self.mode == 7 {
            self.props.StopAnimation(name)?;
            return self.props.InsertScalar(name, value);
        }
        let c = self.props.Compositor()?;
        let animation = c.CreateScalarKeyFrameAnimation()?;
        animation.InsertKeyFrameWithEasingFunction(1.0, value, &c.CreateLinearEasingFunction()?)?;
        animation.SetDuration(span(time))?;
        self.props.StartAnimation(name, &animation)
    }

    fn audio(&self, value: f32, rising: bool) -> Result<()> {
        if self.reduced || self.paused || !matches!(self.mode, 1 | 5) {
            self.props.StopAnimation(h!("level"))?;
            return self.props.InsertScalar(h!("level"), 0.0);
        }
        let envelope = if rising { &self.audio_attack } else { &self.audio_release };
        // Starting a reused animation snapshots its keyframes. Omitting a zero-time
        // keyframe interpolates from the current value, including during interruptions.
        envelope.InsertKeyFrameWithEasingFunction(1.0, value, &self.audio_ease)?;
        self.props.StartAnimation(h!("level"), envelope)
    }

    fn sync(&mut self) -> Result<()> {
        let run = !self.reduced && !self.paused && self.mode != 7;
        if run != self.running {
            for particle in &self.particles {
                if run {
                    particle.visual.StartAnimation(h!("Offset"), &particle.path)?;
                    particle.visual.StartAnimation(h!("Opacity"), &particle.depth)?;
                } else {
                    particle.visual.StopAnimation(h!("Offset"))?;
                    particle.visual.StopAnimation(h!("Opacity"))?;
                    particle.visual.SetOffset(particle.at)?;
                    particle.visual.SetOpacity(particle.opacity)?;
                }
            }
            self.running = run;
        }
        self.cloud.SetOpacity(match self.mode { 7 => 0.38, 8 => 0.82, _ => 1.0 })?;
        self.waves.SetOpacity(if self.paused { 0.0 } else {
            match self.mode { 1 | 5 if !self.reduced => 0.84, 7 => 0.16, _ => 0.28 }
        })?;
        self.props.StopAnimation(h!("pulse"))?;
        self.props.InsertScalar(h!("pulse"), 0.0)?;
        // State changes affect a shared, small breath; particle paths keep their phase.
        if run {
            let (seconds, amount) = match self.mode {
                1 => (2.2, 0.035),
                2 => (1.6, 0.045),
                3 => (1.1, 0.055),
                4 => (2.5, 0.040),
                5 => (2.0, 0.030),
                6 => (0.7, 0.025),
                8 => (5.2, 0.035),
                _ => (6.0, 0.015),
            };
            let c = self.props.Compositor()?;
            let pulse = c.CreateScalarKeyFrameAnimation()?;
            let ease = c.CreateCubicBezierEasingFunction(v2(0.42, 0.0), v2(0.58, 1.0))?;
            pulse.InsertKeyFrame(0.0, 0.0)?;
            if self.mode == 8 {
                // Two gentle requests for attention, followed by a long quiet interval;
                // distinguish waiting for a human from continuous processing/work.
                for (at, value) in [(0.10, amount), (0.22, 0.0), (0.34, amount), (0.46, 0.0)] {
                    pulse.InsertKeyFrameWithEasingFunction(at, value, &ease)?;
                }
            } else {
                pulse.InsertKeyFrameWithEasingFunction(0.5, amount, &ease)?;
            }
            pulse.InsertKeyFrameWithEasingFunction(1.0, 0.0, &ease)?;
            pulse.SetDuration(span(Duration::from_secs_f32(seconds)))?;
            pulse.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
            self.props.StartAnimation(h!("pulse"), &pulse)?;
        }
        self.scalar(h!("hover"), if self.hovered && self.mode != 7 { 1.0 } else { 0.0 }, Duration::from_millis(180))?;
        self.audio(self.level, true)
    }
}

/// Bars that dance to the music.
pub struct Wave {
    pub visual: ShapeVisual,
    props: CompositionPropertySet,
    shapes: Vec<CompositionSpriteShape>,
}
const BAR: [&HSTRING; 5] = [h!("a"), h!("b"), h!("c"), h!("d"), h!("e")];

impl Wave {
    pub fn new(gfx: &Gfx, r: Rect, col: Color) -> Result<Wave> {
        let c = &gfx.compositor;
        let visual = c.CreateShapeVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        let props = c.CreatePropertySet()?;
        let step = r.w / BAR.len() as f32;
        let w = (step * 0.62).round().max(2.0);
        let mut shapes = vec![];
        for (i, n) in BAR.iter().enumerate() {
            props.InsertScalar(n, 0.0)?;
            let geo = c.CreateRoundedRectangleGeometry()?;
            geo.SetCornerRadius(v2(w / 2.0, w / 2.0))?;
            let x = (i as f32 * step + (step - w) / 2.0).round();
            let tall = format!("({w} + ({} - {w}) * p.{n})", r.h);
            for (name, e) in [(h!("Size"), format!("Vector2({w}, {tall})")), (h!("Offset"), format!("Vector2({x}, ({} - {tall}) / 2)", r.h))] {
                let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
                e.SetReferenceParameter(h!("p"), &props)?;
                geo.StartAnimation(name, &e)?;
            }
            let s = c.CreateSpriteShapeWithGeometry(&geo)?;
            visual.Shapes()?.Append(&s)?;
            shapes.push(s);
        }
        let w = Wave { visual, props, shapes };
        w.color(gfx, col)?;
        Ok(w)
    }
    pub fn color(&self, gfx: &Gfx, col: Color) -> Result<()> {
        let b = gfx.compositor.CreateColorBrushWithColor(ui_color(col))?;
        self.shapes.iter().try_for_each(|s| s.SetFillBrush(&b))
    }
    /// Loudness of each bar, 0–1; it is reached in `time`.
    pub fn set(&self, levels: &[f32; 5], time: Duration) -> Result<()> {
        let c = self.props.Compositor()?;
        for (n, v) in BAR.iter().zip(levels) {
            let a = c.CreateScalarKeyFrameAnimation()?;
            a.InsertKeyFrameWithEasingFunction(1.0, v.clamp(0.0, 1.0), &c.CreateLinearEasingFunction()?)?;
            a.SetDuration(span(time))?;
            self.props.StartAnimation(n, &a)?;
        }
        Ok(())
    }
}

/// A line of text too long for its place, passing by with soft edges.
pub struct Marquee {
    pub visual: SpriteVisual,
    _text: Layer,
    _mask: Layer,
}
impl Marquee {
    pub fn new(gfx: &Rc<Gfx>, r: Rect, scale: f32, text: &str, style: TextStyle) -> Result<Marquee> {
        let c = &gfx.compositor;
        // The edge on the left lies before the text, so its first letter is whole at rest.
        const SOFT: f32 = 8.0;
        let r = rect(r.x - SOFT * scale, r.y, r.w + SOFT * scale, r.h);
        let one = gfx.shared.measure(text, style.size, style.weight, None).0.ceil() + 36.0;
        let (w, h) = (r.w / scale, r.h / scale);
        let line = gfx.layer()?;
        line.paint(one + w, h, scale, |p| {
            p.text(text, rect(SOFT, 0.0, one, h), style);
            p.text(text, rect(SOFT + one, 0.0, one, h), style);
        })?;
        let mask = gfx.layer()?;
        mask.paint(w, h, scale, |p| {
            let white = Color::WHITE;
            p.fill_gradient(p.area(), 0.0, &[(0.0, white.alpha(0.0)), (SOFT / w, white), (0.9, white), (1.0, white.alpha(0.0))], true)
        })?;
        let b = c.CreateMaskBrush()?;
        b.SetSource(line.brush())?;
        b.SetMask(mask.brush())?;
        let visual = c.CreateSpriteVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        visual.SetBrush(&b)?;
        // Rest, pass by, rest again.
        let a = c.CreateScalarKeyFrameAnimation()?;
        let linear = c.CreateLinearEasingFunction()?;
        let (rest, go) = (3.0, one / 32.0);
        a.InsertKeyFrame(0.0, 0.0)?;
        a.InsertKeyFrame(rest / (rest + go), 0.0)?;
        a.InsertKeyFrameWithEasingFunction(1.0, -(one * scale).round(), &linear)?;
        a.SetDuration(span(Duration::from_secs_f32(rest + go)))?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        line.brush().StartAnimation(h!("Offset.X"), &a)?;
        Ok(Marquee { visual, _text: line, _mask: mask })
    }
}

/// Let a strip of scrolled content fade out at the edges of its view instead of being cut off.
/// `scroller` moves the strips, `y` is the strip's place on it, `view` and `total` are heights.
pub fn soft_edges(gfx: &Gfx, strip: &Layer, scroller: &Visual, y: f32, view: f32, total: f32, soft: f32) -> Result<()> {
    let c = &gfx.compositor;
    let g = c.CreateLinearGradientBrush()?;
    g.SetMappingMode(CompositionMappingMode::Absolute)?;
    g.SetStartPoint(v2(0.0, 0.0))?;
    g.SetEndPoint(v2(0.0, view))?;
    let expr = |e: String| -> Result<ExpressionAnimation> {
        let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
        e.SetReferenceParameter(h!("s"), scroller)?;
        Ok(e)
    };
    // Nothing fades at an end that has been reached.
    let top = format!("Clamp(-s.Offset.Y, 0, {soft}) / {view}");
    let bottom = format!("1 - Clamp({total} - {view} + s.Offset.Y, 0, {soft}) / {view}");
    for (a, at) in [(0.0, None), (1.0, Some(top)), (1.0, Some(bottom)), (0.0, None)] {
        let last = g.ColorStops()?.Size()? == 3;
        let s = c.CreateColorGradientStopWithOffsetAndColor(last as u8 as f32, ui_color(Color::WHITE.alpha(a)))?;
        if let Some(e) = at {
            s.StartAnimation(h!("Offset"), &expr(e)?)?;
        }
        g.ColorStops()?.Append(&s)?;
    }
    g.StartAnimation(h!("Offset"), &expr(format!("Vector2(0, -s.Offset.Y - {y})"))?)?;
    let b = c.CreateMaskBrush()?;
    b.SetSource(strip.brush())?;
    b.SetMask(&g)?;
    strip.visual.SetBrush(&b)
}

/// The blinking line in a text field.
pub struct Caret {
    pub visual: SpriteVisual,
}
impl Caret {
    pub fn new(gfx: &Gfx, col: Color) -> Result<Caret> {
        let visual = gfx.compositor.CreateSpriteVisual()?;
        visual.SetBrush(&gfx.compositor.CreateColorBrushWithColor(ui_color(col))?)?;
        Ok(Caret { visual })
    }
    /// Every move starts the blink over, so it is always visible while typing.
    pub fn place(&self, r: Rect) -> Result<()> {
        self.visual.SetOffset(v3(r.x.round(), r.y.round()))?;
        self.visual.SetSize(v2(r.w.max(1.0).round(), r.h.round()))?;
        let c = self.visual.Compositor()?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        let step = c.CreateStepEasingFunctionWithStepCount(1)?;
        a.InsertKeyFrame(0.0, 1.0)?;
        a.InsertKeyFrameWithEasingFunction(0.5, 0.0, &step)?;
        a.InsertKeyFrameWithEasingFunction(1.0, 1.0, &step)?;
        a.SetDuration(span(Duration::from_millis(1060)))?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        self.visual.StartAnimation(h!("Opacity"), &a)
    }
}

/// How far the pointer reaches: icons near it grow. One per bar.
pub struct Lens {
    pub props: CompositionPropertySet,
}
impl Lens {
    pub fn new(gfx: &Gfx) -> Result<Lens> {
        let props = gfx.compositor.CreatePropertySet()?;
        props.InsertScalar(h!("x"), 0.0)?;
        props.InsertScalar(h!("k"), 0.0)?;
        Ok(Lens { props })
    }
    /// Let a visual centred at `x` (in the lens' coordinates) grow up to `max` times.
    pub fn attach(&self, v: &Visual, reach: f32, max: f32) -> Result<()> {
        let c = v.Compositor()?;
        let near = "Max(0, 1 - Abs(this.Target.Offset.X + this.Target.Size.X / 2 - l.x) / r)";
        let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector3(1 + l.k * m * {near} * {near} * (3 - 2 * {near}), 1 + l.k * m * {near} * {near} * (3 - 2 * {near}), 1)")))?;
        e.SetReferenceParameter(h!("l"), &self.props)?;
        e.SetScalarParameter(h!("r"), reach)?;
        e.SetScalarParameter(h!("m"), max - 1.0)?;
        v.StartAnimation(h!("Scale"), &e)
    }
    pub fn follow(&self, x: f32) -> Result<()> {
        self.props.InsertScalar(h!("x"), x)
    }
    /// 1 while the pointer is over the bar, 0 otherwise.
    pub fn strength(&self, k: f32, time: Duration) -> Result<()> {
        let c = self.props.Compositor()?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(1.0, k)?;
        a.SetDuration(span(time.max(Duration::from_millis(1))))?;
        self.props.StartAnimation(h!("k"), &a)
    }
}
