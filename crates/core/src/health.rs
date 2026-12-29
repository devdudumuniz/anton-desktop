//! Read-only health readings and Portuguese answers. One sample feeds voice, text and charts.
//! All amounts are bytes. No process control, diagnosis of leaks, network access or persistence.
use crate::assistant::{self, Reply};
use std::collections::VecDeque;

pub const MAX_AGE_SECS: i64 = 10;
pub const HISTORY_POINTS: usize = 120;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    pub physical_total: Option<u64>,
    pub physical_available: Option<u64>,
    pub committed: Option<u64>,
    pub commit_limit: Option<u64>,
    /// Standby plus system working set; overlaps other categories and is not an additive slice.
    pub system_cache: Option<u64>,
    /// These pools are distinct counters, not additional physical memory to add to used().
    pub kernel_paged: Option<u64>,
    pub kernel_nonpaged: Option<u64>,
}
impl Memory {
    pub fn used(&self) -> Option<u64> { self.physical_total?.checked_sub(self.physical_available?) }
    pub fn fraction(&self) -> Option<f32> {
        let total = self.physical_total?;
        (total > 0).then(|| self.used().map(|used| used as f32 / total as f32)).flatten()
    }
    pub fn commit_fraction(&self) -> Option<f32> {
        let (used, limit) = (self.committed?, self.commit_limit?);
        (limit > 0 && used <= limit).then_some(used as f32 / limit.max(1) as f32)
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Application {
    /// Image path used as an opaque identity in memory, not written to history or the reply.
    pub exe: String,
    /// Fraction of whole-machine CPU capacity. None until a valid delta is available.
    pub cpu: Option<f32>,
    /// Sum of resident private working sets of distinct identified processes. No shared pages.
    pub resident_private: Option<u64>,
    /// Private committed virtual memory, including pages that need not be resident.
    pub private_commit: Option<u64>,
    /// Total resident working set only for a single-process image. Never sum shared WS pages.
    pub working_set: Option<u64>,
    pub process_count: u32,
    pub measured_count: u32,
    pub commit_count: u32,
}
impl Application {
    pub fn name(&self) -> &str {
        self.exe.rsplit(['\\', '/']).next().filter(|s| !s.is_empty()).unwrap_or("Aplicativo sem nome")
    }
    pub fn resident_complete(&self) -> bool { self.process_count > 0 && self.measured_count == self.process_count }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    pub enumerated: u32,
    pub identified: u32,
    pub measured: u32,
    pub inaccessible: u32,
    pub unavailable: u32,
    pub truncated: bool,
}
impl Coverage {
    pub fn partial(&self) -> bool { self.truncated || self.inaccessible > 0 || self.unavailable > 0 || self.measured < self.identified }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Applications {
    pub rows: Vec<Application>,
    pub coverage: Coverage,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Disk {
    pub name: String,
    pub free: u64,
    pub total: u64,
    pub busy: Option<f32>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network { pub down: f64, pub up: f64 }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub id: u64,
    /// UTC Unix seconds at the beginning of collection, not a shifted local civil timestamp.
    pub at: i64,
    pub duration_ms: u64,
    pub cpu: Option<f32>,
    pub memory: Memory,
    /// None means not collected; an empty vector means no disks were observed in this reading.
    pub disks: Option<Vec<Disk>>,
    pub network: Option<Network>,
    pub apps: Option<Applications>,
    pub gpu: Option<f32>,
    pub temperature_c: Option<f32>,
}
impl Snapshot {
    pub fn fresh(&self, now: i64) -> bool { self.at > 0 && now >= self.at && now.saturating_sub(self.at) <= MAX_AGE_SECS }
    pub fn top_memory(&self, count: usize) -> Vec<&Application> {
        let Some(apps) = &self.apps else { return vec![] };
        let mut rows: Vec<_> = apps.rows.iter().filter(|a| a.resident_private.is_some()).collect();
        rows.sort_by(|a, b| b.resident_private.cmp(&a.resident_private).then(a.exe.cmp(&b.exe)));
        rows.truncate(count.min(12));
        rows
    }
    pub fn top_cpu(&self, count: usize) -> Vec<&Application> {
        let Some(apps) = &self.apps else { return vec![] };
        let mut rows: Vec<_> = apps.rows.iter().filter(|a| a.cpu.is_some_and(|c| c.is_finite() && (0.0..=1.0).contains(&c))).collect();
        rows.sort_by(|a, b| b.cpu.unwrap_or(0.0).total_cmp(&a.cpu.unwrap_or(0.0)).then(a.exe.cmp(&b.exe)));
        rows.truncate(count.min(12));
        rows
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Query { Overview, Memory, TopMemory, Cpu, TopCpu, Disks, Network, Gpu, Temperature, MemoryHistory }
impl Query {
    pub fn applications(self) -> bool { matches!(self, Self::Overview | Self::TopMemory | Self::TopCpu) }
    pub fn disks(self) -> bool { matches!(self, Self::Overview | Self::Disks) }
}
pub fn query(input: &str) -> Option<Query> {
    if input.len() > 512 || input.contains([';', '\n', '\r']) || assistant::quoted(input) { return None; }
    let text = assistant::words(assistant::request(input));
    Some(match text.as_str() {
        "como esta meu computador" | "como esta o computador" | "como esta meu pc" | "saude do computador" => Query::Overview,
        "uso de memoria" | "uso de ram" | "como esta a memoria" | "memoria fisica disponivel" | "memoria comprometida" | "quanto de ram esta em uso" => Query::Memory,
        "o que esta consumindo mais memoria" | "quem esta consumindo mais memoria" | "quais aplicativos consomem mais ram" |
        "quais aplicativos estao consumindo mais memoria" | "maiores consumidores de memoria" => Query::TopMemory,
        "uso de cpu" | "como esta a cpu" | "uso do processador" => Query::Cpu,
        "quem esta usando mais cpu" | "o que esta consumindo mais cpu" | "maiores consumidores de cpu" => Query::TopCpu,
        "espaco livre" | "espaco nos discos" | "espaco no disco" | "como estao os discos" => Query::Disks,
        "uso da rede" | "trafego da rede" | "velocidade da rede agora" => Query::Network,
        "uso de gpu" | "como esta a gpu" => Query::Gpu,
        "temperatura do computador" | "temperatura da cpu" => Query::Temperature,
        "historico de memoria" | "historico de ram" => Query::MemoryHistory,
        _ => return None,
    })
}
pub fn is_query(input: &str) -> bool { query(input).is_some() }
pub fn bytes(value: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    if value >= 1024 * 1024 * 1024 { format!("{:.1} GiB", value as f64 / GIB) }
    else { format!("{:.0} MiB", value as f64 / (1024.0 * 1024.0)) }
}
fn percent(value: Option<f32>) -> String {
    value.filter(|v| v.is_finite() && (0.0..=1.0).contains(v)).map_or("não disponível".into(), |v| format!("{:.0}%", v * 100.0))
}
fn memory_lines(sample: &Snapshot) -> Vec<String> {
    let memory = &sample.memory;
    let mut lines = vec![];
    if let (Some(used), Some(total), Some(available)) = (memory.used(), memory.physical_total, memory.physical_available) {
        lines.push(format!("RAM física: {} em uso de {} ({}); {} disponíveis.", bytes(used), bytes(total), percent(memory.fraction()), bytes(available)));
    } else { lines.push("RAM física sem leitura válida nesta amostra.".into()); }
    if let (Some(used), Some(limit)) = (memory.committed, memory.commit_limit) {
        lines.push(format!("Comprometimento do sistema: {} de {}. É memória virtual comprometida, não RAM residente.", bytes(used), bytes(limit)));
    }
    lines
}
fn top_memory(sample: &Snapshot) -> Vec<String> {
    let Some(apps) = &sample.apps else { return vec!["Lista de aplicativos ainda não coletada. Solicite uma leitura atualizada.".into()] };
    let rows = sample.top_memory(6);
    let mut out = rows.iter().map(|a| {
        let partial = if a.resident_complete() { "" } else { "pelo menos " };
        format!("{}: {partial}{} de residente privada · {} processo(s) identificado(s).", a.name(), bytes(a.resident_private.unwrap_or(0)), a.process_count)
    }).collect::<Vec<_>>();
    if out.is_empty() { out.push("Nenhum aplicativo teve residente privada confirmada nesta leitura.".into()); }
    if apps.coverage.partial() {
        out.push(format!("Leitura parcial: {} processos enumerados, {} identificados, {} medidos; {} sem acesso e {} sem medição. A ordem vale para os valores observados.",
            apps.coverage.enumerated, apps.coverage.identified, apps.coverage.measured, apps.coverage.inaccessible, apps.coverage.unavailable));
        if apps.coverage.truncated { out.push("A coleta atingiu seu limite de tempo ou quantidade, ou a enumeração ficou indisponível.".into()); }
    }
    out.push("Residente privada exclui páginas compartilhadas. O agrupamento é por imagem executável; não é a soma total da RAM do sistema.".into());
    out
}
/// Returns None for non-query commands. The shell owns one-shot refresh, rendering and speech;
/// passing the same Snapshot makes the answer and chart share definition, sample and timestamp.
pub fn answer(input: &str, sample: Option<&Snapshot>, now: i64) -> Option<Reply> {
    let request = query(input)?;
    let Some(sample) = sample else { return Some(Reply::new("Ainda não há uma leitura do computador. Aguardando uma amostra real.")); };
    let mut details = match request {
        Query::Overview => {
            let mut lines = vec![format!("CPU: {} da capacidade total.", percent(sample.cpu))];
            lines.extend(memory_lines(sample));
            if sample.apps.is_some() { lines.extend(top_memory(sample)); }
            lines
        }
        Query::Memory | Query::MemoryHistory => memory_lines(sample),
        Query::TopMemory => top_memory(sample),
        Query::Cpu => vec![format!("CPU: {} da capacidade total.", percent(sample.cpu))],
        Query::TopCpu => {
            let rows = sample.top_cpu(6);
            if rows.is_empty() { vec!["Sem deltas válidos por aplicativo. A primeira coleta estabelece a referência; aguarde a próxima.".into()] }
            else { rows.iter().map(|a| format!("{}: {} da capacidade total de CPU.", a.name(), percent(a.cpu))).collect() }
        }
        Query::Disks => match &sample.disks {
            None => vec!["Discos não foram consultados nesta amostra.".into()],
            Some(rows) if rows.is_empty() => vec!["Nenhum disco fixo foi observado nesta amostra.".into()],
            Some(rows) => rows.iter().map(|d| format!("{}: {} livres de {}.", d.name, bytes(d.free), bytes(d.total))).collect(),
        },
        Query::Network => match &sample.network {
            Some(n) if n.down.is_finite() && n.up.is_finite() && n.down >= 0.0 && n.up >= 0.0 =>
                vec![format!("Recebendo {} por segundo; enviando {} por segundo na interface selecionada pela rota do Windows. É tráfego observado, não a velocidade contratada.", bytes(n.down as u64), bytes(n.up as u64))],
            _ => vec!["Sem dois pontos válidos para medir a taxa de rede.".into()],
        },
        Query::Gpu => vec![sample.gpu.map_or("GPU sem medição suportada nesta coleta.".into(), |v| format!("GPU: {}.", percent(Some(v))))],
        Query::Temperature => vec![sample.temperature_c.filter(|v| v.is_finite()).map_or("Temperatura sem sensor suportado nesta coleta.".into(), |v| format!("Temperatura informada pelo sensor: {v:.0} °C."))],
    };
    if request == Query::MemoryHistory { details.push("O gráfico recente usa RAM física em uso/total. Não representa a soma dos aplicativos nem memória comprometida.".into()); }
    if sample.at > 0 && now >= sample.at {
        details.push(format!("Leitura local há {} segundo(s).", now.saturating_sub(sample.at)));
    } else { details.push("Instante da leitura indisponível ou relógio alterado.".into()); }
    let summary = if !sample.fresh(now) {
        "A leitura está desatualizada. Os valores abaixo são da última amostra.".into()
    } else if request == Query::TopMemory {
        let mut text = sample.top_memory(1).first().map_or_else(
            || "Não consegui medir a RAM privada dos aplicativos.".into(),
            |app| {
                let bound = if app.resident_complete() { "" } else { "pelo menos " };
                let size = bytes(app.resident_private.unwrap_or(0));
                format!("Entre os aplicativos medidos, {} usa mais RAM privada, com {bound}{size}.", app.name())
            },
        );
        if let Some(available) = sample.memory.physical_available.filter(|_| sample.memory.used().is_some()) {
            text.push_str(&format!(" Há {} disponíveis.", bytes(available)));
        }
        text
    } else if request == Query::Overview {
        format!("CPU em {} e RAM física em {}.", percent(sample.cpu), percent(sample.memory.fraction()))
    } else if request == Query::TopCpu {
        sample.top_cpu(1).first().map_or_else(
            || "Ainda não há duas medições válidas por aplicativo.".to_owned(),
            |app| format!("{} lidera o uso de CPU com {}.", app.name(), percent(app.cpu)),
        )
    } else {
        details.first().cloned().unwrap_or_else(|| "Leitura indisponível.".into())
    };
    if details.first() == Some(&summary) && !matches!(request, Query::Gpu | Query::Temperature | Query::Network) {
        details.remove(0);
    }
    Some(Reply { summary, details })
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemoryPoint {
    pub id: u64,
    pub at: i64,
    pub used: Option<u64>,
    pub total: Option<u64>,
}
impl MemoryPoint {
    pub fn fraction(&self) -> Option<f32> {
        let (used, total) = (self.used?, self.total?);
        (total > 0 && used <= total).then_some(used as f32 / total.max(1) as f32)
    }
}
#[derive(Clone, Debug, Default)]
pub struct History { points: VecDeque<MemoryPoint> }
impl History {
    pub fn push(&mut self, sample: &Snapshot) -> bool {
        if self.points.back().is_some_and(|p| p.id == sample.id) { return false; }
        if self.points.back().is_some_and(|p| sample.at < p.at) { self.points.clear(); }
        self.points.push_back(MemoryPoint { id: sample.id, at: sample.at, used: sample.memory.used(), total: sample.memory.physical_total });
        while self.points.len() > HISTORY_POINTS { self.points.pop_front(); }
        true
    }
    pub fn points(&self) -> impl Iterator<Item = &MemoryPoint> { self.points.iter() }
    pub fn clear(&mut self) { self.points.clear(); }
}

/// Optional alerts over the existing sample stream; zero disables each metric independently.
/// Keep one instance with its Sampler: IDs must increase. No timers, collection or persistence.
#[derive(Default, Debug)]
pub struct Pressure {
    last: Option<(u64, i64)>,
    cpu: PressureMetric,
    memory: PressureMetric,
}
impl Pressure {
    /// Three consecutive valid high samples trigger once. A five-point fall rearms the metric.
    /// A missing ID, clock regression or gap over MAX_AGE_SECS starts a new observation window.
    /// Unknown values break only the pending streak; they do not prove recovery from an alert.
    pub fn observe(&mut self, sample: &Snapshot, cpu_threshold: u8, memory_threshold: u8) -> Option<String> {
        self.cpu.configure(cpu_threshold);
        self.memory.configure(memory_threshold);
        if self.cpu.threshold == 0 && self.memory.threshold == 0 { self.last = None; return None; }
        if sample.id == 0 || sample.at <= 0 {
            self.cpu.consecutive = 0;
            self.memory.consecutive = 0;
            return None;
        }
        // Ignore repeated or older deliveries without counting a sample twice or moving the watermark.
        if self.last.is_some_and(|(id, _)| sample.id <= id) { return None; }
        if self.last.is_some_and(|(id, at)| id.checked_add(1) != Some(sample.id)
            || sample.at < at || sample.at.saturating_sub(at) > MAX_AGE_SECS) {
            self.cpu.reset();
            self.memory.reset();
        }
        self.last = Some((sample.id, sample.at));
        let mut notices = vec![];
        if let Some(value) = self.cpu.observe(sample.cpu) {
            notices.push(format!("CPU em {} após três leituras consecutivas no limite de {}% ou acima.", percent(Some(value)), self.cpu.threshold));
        }
        if let Some(value) = self.memory.observe(sample.memory.fraction()) {
            notices.push(format!("RAM física em {} após três leituras consecutivas no limite de {}% ou acima.", percent(Some(value)), self.memory.threshold));
        }
        (!notices.is_empty()).then(|| notices.join("\n"))
    }
}
#[derive(Default, Debug)]
struct PressureMetric { threshold: u8, consecutive: u8, alerted: bool }
impl PressureMetric {
    fn configure(&mut self, threshold: u8) {
        // Reject out-of-range configuration instead of silently enabling a different threshold.
        let threshold = if threshold <= 100 { threshold } else { 0 };
        if self.threshold != threshold { self.threshold = threshold; self.reset(); }
    }
    fn reset(&mut self) { self.consecutive = 0; self.alerted = false; }
    fn observe(&mut self, value: Option<f32>) -> Option<f32> {
        if self.threshold == 0 { self.reset(); return None; }
        let Some(value) = value.filter(|v| v.is_finite() && (0.0..=1.0).contains(v)) else {
            self.consecutive = 0;
            return None;
        };
        let percent = value * 100.0;
        if percent <= self.threshold.saturating_sub(5) as f32 { self.reset(); return None; }
        if percent < self.threshold as f32 { self.consecutive = 0; return None; }
        if self.alerted { return None; }
        self.consecutive += 1;
        if self.consecutive < 3 { return None; }
        self.alerted = true;
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn reading() -> Snapshot {
        Snapshot { id: 7, at: 1000, cpu: Some(0.25), memory: Memory { physical_total: Some(16 << 30),
            physical_available: Some(4 << 30), committed: Some(20 << 30), commit_limit: Some(32 << 30), ..Default::default() },
            apps: Some(Applications { rows: vec![Application { exe: "C:\\Example\\reader.exe".into(), resident_private: Some(2 << 30),
                private_commit: Some(6 << 30), process_count: 2, measured_count: 2, ..Default::default() }], ..Default::default() }), ..Default::default() }
    }
    #[test]
    fn spoken_summary_uses_the_same_resident_and_available_bytes_as_the_chart() {
        let s = reading();
        let spoken = answer("Ei, Anton, o que está consumindo mais memória?", Some(&s), 1001).unwrap().spoken(false);
        assert!(spoken.contains("reader.exe"));
        assert!(spoken.contains(&bytes(2 << 30)) && spoken.contains(&bytes(4 << 30)));
        assert!(!spoken.contains(&bytes(6 << 30)) && !spoken.contains("Example"));
    }
    #[test]
    fn physical_and_committed_memory_remain_distinct() {
        let sample = reading();
        assert_eq!(sample.memory.used(), Some(12 << 30));
        assert_eq!(sample.memory.fraction(), Some(0.75));
        assert_eq!(sample.apps.as_ref().unwrap().rows[0].resident_private, Some(2 << 30));
        let reply = answer("uso de memória", Some(&sample), 1001).unwrap();
        assert!(reply.details.iter().any(|l| l.contains("não RAM residente")));
        let mut bad = sample.memory;
        bad.physical_available = Some(17 << 30);
        assert!(bad.used().is_none() && bad.fraction().is_none());
    }
    #[test]
    fn unknown_memory_is_not_ranked_as_zero_and_partial_values_are_labeled() {
        let mut sample = reading();
        let apps = sample.apps.as_mut().unwrap();
        apps.rows.push(Application { exe: "unavailable.exe".into(), ..Default::default() });
        apps.rows.push(Application { exe: "empty.exe".into(), resident_private: Some(0), process_count: 1, measured_count: 1, ..Default::default() });
        apps.rows[0].measured_count = 1;
        apps.coverage.inaccessible = 1;
        assert_eq!(sample.top_memory(12).len(), 2);
        let reply = answer("o que está consumindo mais memória?", Some(&sample), 1001).unwrap();
        assert!(reply.details.iter().any(|l| l.contains("pelo menos")));
        assert!(reply.details.iter().any(|l| l.contains("Leitura parcial")));
        assert!(!reply.full_text().contains("C:\\Example"));
    }
    #[test]
    fn stale_missing_and_unavailable_sensors_are_not_current_measurements() {
        let sample = reading();
        assert!(answer("uso de ram", Some(&sample), 1020).unwrap().summary.contains("desatualizada"));
        assert!(answer("uso de ram", None, 1000).unwrap().summary.contains("amostra real"));
        assert!(answer("uso de gpu", Some(&sample), 1000).unwrap().details[0].contains("sem medição"));
        assert!(answer("temperatura da cpu", Some(&sample), 1000).unwrap().details[0].contains("sem sensor"));
        assert!(!sample.fresh(999));
    }
    #[test]
    fn queries_never_close_or_change_processes() {
        for text in ["feche o aplicativo de maior consumo", "não mostre o uso de ram", "uso de ram; encerre o processo", "Exemplo: uso de ram", "“uso de ram”"] {
            assert!(query(text).is_none(), "{text}");
        }
        assert_eq!(query("Anton, o que está consumindo mais memória?"), Some(Query::TopMemory));
        assert_eq!(query("Ei, Anton, o que está consumindo mais memória?"), Some(Query::TopMemory));
        assert!(Query::TopMemory.applications());
    }
    #[test]
    fn network_answers_only_report_valid_observed_traffic_without_technical_identifiers() {
        let mut sample = reading();
        sample.network = Some(Network { down: 1024.0 * 1024.0, up: 0.0 });
        let reply = answer("uso da rede", Some(&sample), 1001).unwrap();
        assert!(reply.details[0].contains("rota do Windows"));
        assert!(reply.details[0].contains("1 MiB"));
        assert!(!reply.full_text().contains("Amostra 7"));
        sample.network.as_mut().unwrap().down = f64::NAN;
        assert!(answer("uso da rede", Some(&sample), 1001).unwrap().details[0].contains("Sem dois pontos válidos"));
    }
    #[test]
    fn history_matches_physical_chart_definition_without_duplicates() {
        let mut sample = reading();
        let mut history = History::default();
        assert!(history.push(&sample));
        assert!(!history.push(&sample));
        assert_eq!(history.points().last().unwrap().fraction(), sample.memory.fraction());
        for id in 8..200 { sample.id = id; sample.at += 2; history.push(&sample); }
        assert_eq!(history.points().count(), HISTORY_POINTS);
        sample.id = 201;
        sample.at = 1;
        history.push(&sample);
        assert_eq!(history.points().count(), 1);
    }
    fn pressure_sample(id: u64, cpu: Option<f32>, memory_percent: u64) -> Snapshot {
        Snapshot { id, at: 1000 + id as i64, cpu, memory: Memory { physical_total: Some(100),
            physical_available: 100u64.checked_sub(memory_percent), ..Default::default() }, ..Default::default() }
    }
    #[test]
    fn pressure_is_opt_in_and_metrics_have_independent_valid_streaks() {
        let mut pressure = Pressure::default();
        for id in 1..=4 { assert!(pressure.observe(&pressure_sample(id, Some(0.95), 95), 0, 0).is_none()); }
        assert!(pressure.observe(&pressure_sample(5, Some(0.9), 90), 80, 80).is_none());
        assert!(pressure.observe(&pressure_sample(6, None, 90), 80, 80).is_none());
        let notice = pressure.observe(&pressure_sample(7, Some(0.9), 90), 80, 80).unwrap();
        assert!(notice.contains("RAM física") && !notice.contains("CPU"));
        assert!(pressure.observe(&pressure_sample(8, Some(0.9), 90), 80, 80).is_none());
        let notice = pressure.observe(&pressure_sample(9, Some(0.9), 90), 80, 80).unwrap();
        assert!(notice.contains("CPU") && !notice.contains("RAM física"));
    }
    #[test]
    fn pressure_does_not_count_repeated_or_older_deliveries_twice() {
        let mut pressure = Pressure::default();
        let first = pressure_sample(1, Some(0.9), 90);
        assert!(pressure.observe(&first, 80, 80).is_none());
        assert!(pressure.observe(&first, 80, 80).is_none());
        assert!(pressure.observe(&pressure_sample(2, Some(0.9), 90), 80, 80).is_none());
        assert!(pressure.observe(&first, 80, 80).is_none());
        let third = pressure_sample(3, Some(0.9), 90);
        let notice = pressure.observe(&third, 80, 80).unwrap();
        assert!(notice.contains("CPU") && notice.contains("RAM física"));
        assert!(pressure.observe(&third, 80, 80).is_none());
    }
    #[test]
    fn pressure_requires_five_point_recovery_before_rearming() {
        let mut pressure = Pressure::default();
        for id in 1..=3 { assert_eq!(pressure.observe(&pressure_sample(id, Some(0.9), 0), 80, 0).is_some(), id == 3); }
        assert!(pressure.observe(&pressure_sample(4, None, 0), 80, 0).is_none());
        assert!(pressure.observe(&pressure_sample(5, Some(0.76), 0), 80, 0).is_none());
        for id in 6..=8 { assert!(pressure.observe(&pressure_sample(id, Some(0.9), 0), 80, 0).is_none()); }
        assert!(pressure.observe(&pressure_sample(9, Some(0.75), 0), 80, 0).is_none());
        for id in 10..=12 { assert_eq!(pressure.observe(&pressure_sample(id, Some(0.9), 0), 80, 0).is_some(), id == 12); }
    }
    #[test]
    fn pressure_resets_on_gaps_clock_regression_and_configuration_changes() {
        let mut pressure = Pressure::default();
        assert!(pressure.observe(&pressure_sample(1, Some(0.9), 90), 80, 0).is_none());
        assert!(pressure.observe(&pressure_sample(2, Some(0.9), 90), 80, 0).is_none());
        let mut sample = pressure_sample(3, Some(0.9), 90);
        sample.at += MAX_AGE_SECS + 1;
        assert!(pressure.observe(&sample, 80, 0).is_none());
        // Going back to the ordinary clock breaks the streak again.
        assert!(pressure.observe(&pressure_sample(4, Some(0.9), 90), 80, 0).is_none());
        assert!(pressure.observe(&pressure_sample(5, Some(0.9), 90), 80, 0).is_none());
        assert!(pressure.observe(&pressure_sample(7, Some(0.9), 90), 80, 0).is_none());
        assert!(pressure.observe(&pressure_sample(8, Some(0.9), 90), 0, 0).is_none());
        assert!(pressure.observe(&pressure_sample(9, Some(0.9), 90), 80, 0).is_none());
        assert!(pressure.observe(&pressure_sample(10, Some(0.9), 90), 95, 0).is_none());
        for id in 11..=13 { assert_eq!(pressure.observe(&pressure_sample(id, Some(1.0), 90), 95, 0).is_some(), id == 13); }
        for id in 14..=17 { assert!(pressure.observe(&pressure_sample(id, Some(1.0), 90), 101, 255).is_none()); }
    }
    #[test]
    fn pressure_invalid_values_and_physical_memory_gaps_are_not_zero_readings() {
        let mut pressure = Pressure::default();
        for (index, cpu) in [Some(f32::NAN), Some(f32::INFINITY), Some(-0.1), Some(1.1), None].into_iter().enumerate() {
            assert!(pressure.observe(&pressure_sample(index as u64 + 1, cpu, 101), 80, 80).is_none());
        }
        for id in 6..=8 { assert_eq!(pressure.observe(&pressure_sample(id, Some(0.9), 90), 80, 80).is_some(), id == 8); }
        let mut sample = pressure_sample(9, Some(0.9), 90);
        sample.at = 0;
        assert!(pressure.observe(&sample, 80, 80).is_none());
    }
}
