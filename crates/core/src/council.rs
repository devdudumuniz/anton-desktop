//! Explicit proposals and recorded reviews. Requesting review is not proof of delivery.
//! No opinions, approvals, reviewers or task completion are inferred by this module.
use crate::sessions::{clean_text, Provider};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_BYTES: usize = 1024 * 1024;
pub const MAX_PROPOSALS: usize = 256;
pub const MAX_REVIEWS: usize = 64;
pub const MAX_DECISIONS: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Idea,
    Project,
}
impl Kind {
    pub fn label(self) -> &'static str { match self { Self::Idea => "Ideia", Self::Project => "Projeto" } }
}

/// A correction follows the existing execution path; it is never silently turned
/// into a proposal. Callers select this intent explicitly, not by guessing text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkKind { Correction, Idea, Project }
impl WorkKind {
    pub fn proposal_kind(self) -> Option<Kind> {
        match self { Self::Correction => None, Self::Idea => Some(Kind::Idea), Self::Project => Some(Kind::Project) }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Proposed,
    Reviewing,
    Approved,
    Rejected,
    Deferred,
}
impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Proposed => "Proposta", Self::Reviewing => "Em avaliação", Self::Approved => "Aprovada",
            Self::Rejected => "Rejeitada", Self::Deferred => "Adiada",
        }
    }
    pub fn is_final(self) -> bool { matches!(self, Self::Approved | Self::Rejected) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict { Approve, Revise, Reject }
impl Verdict {
    pub fn label(self) -> &'static str {
        match self { Self::Approve => "Aprovar", Self::Revise => "Revisar", Self::Reject => "Rejeitar" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice { Approve, Reject, Defer }
impl Choice {
    fn status(self) -> Status {
        match self { Self::Approve => Status::Approved, Self::Reject => Status::Rejected, Self::Defer => Status::Deferred }
    }
}

/// A supplied agent review, with its own evidence and receipt/reference. Text is
/// display data only. Presence is an explicit record, not cryptographic proof of
/// agent authorship; no file/URL in these fields is evaluated or opened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentReview {
    pub id: String,
    pub author: String,
    pub provider: Provider,
    pub rationale: String,
    pub evidence: String,
    pub reference: String,
    pub verdict: Verdict,
    pub at: i64,
}

/// A human action is kept separately from an agent's opinion. `confirmed` must
/// come from an explicit human choice in the caller, never an agent verdict.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanDecision {
    pub author: String,
    pub choice: Choice,
    pub rationale: String,
    pub reference: String,
    pub confirmed: bool,
    pub at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub status: Status,
    pub created_at: i64,
    pub updated_at: i64,
    pub reviews: Vec<AgentReview>,
    pub decisions: Vec<HumanDecision>,
}
impl Proposal {
    pub fn has_review(&self) -> bool { !self.reviews.is_empty() }
    pub fn can_decide(&self, choice: Choice) -> bool {
        !self.status.is_final() && (choice == Choice::Defer || self.status == Status::Reviewing && self.has_review())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Board {
    pub version: u32,
    pub updated_at: i64,
    pub proposals: Vec<Proposal>,
}
impl Default for Board {
    fn default() -> Self { Self { version: 1, updated_at: 0, proposals: vec![] } }
}

fn identifier(value: &str) -> bool {
    !value.is_empty() && value.len() <= 96 && value.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b':'))
}
fn display(value: &str, maximum: usize) -> bool {
    !value.is_empty() && value.chars().count() <= maximum && value == clean_text(value, maximum)
}
fn review_valid(review: &AgentReview) -> bool {
    identifier(&review.id) && display(&review.author, 80) && display(&review.rationale, 2000)
        && display(&review.evidence, 2000) && display(&review.reference, 512) && review.at > 0
}
fn decision_valid(decision: &HumanDecision) -> bool {
    decision.confirmed && display(&decision.author, 80) && display(&decision.rationale, 2000)
        && display(&decision.reference, 512) && decision.at > 0
}

impl Board {
    pub fn parse_json(text: &str) -> Result<Self, String> {
        if text.len() > MAX_BYTES { return Err("council.json excede 1 MiB".into()); }
        let board: Self = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|_| "council.json não contém um registro de propostas válido".to_string())?;
        board.validate()?;
        Ok(board)
    }

    pub fn encode(&self) -> Result<String, String> {
        self.validate()?;
        serde_json::to_string_pretty(self).map_err(|_| "Não foi possível serializar as propostas".into())
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 { return Err("Versão de council.json não suportada".into()); }
        if self.updated_at < 0 || self.proposals.len() > MAX_PROPOSALS { return Err("Limite ou data do conselho inválidos".into()); }
        let mut ids = BTreeSet::new();
        for proposal in &self.proposals {
            if !identifier(&proposal.id) || !ids.insert(&proposal.id) { return Err("ID de proposta inválido ou repetido".into()); }
            if !display(&proposal.title, 240) { return Err("O título da proposta deve ser texto simples de até 240 caracteres".into()); }
            if proposal.created_at <= 0 || proposal.updated_at < proposal.created_at || proposal.updated_at > self.updated_at {
                return Err("Datas de proposta inconsistentes".into());
            }
            if proposal.reviews.len() > MAX_REVIEWS || proposal.decisions.len() > MAX_DECISIONS { return Err("Limite de avaliações ou decisões excedido".into()); }
            let mut review_ids = BTreeSet::new();
            for review in &proposal.reviews {
                if !review_valid(review) || !review_ids.insert(&review.id) { return Err("Avaliação exige autor, provedor, motivo, evidência e referência válidos".into()); }
                if review.at < proposal.created_at || review.at > proposal.updated_at { return Err("Data de avaliação inconsistente".into()); }
            }
            let mut previous = proposal.created_at;
            for (index, decision) in proposal.decisions.iter().enumerate() {
                if !decision_valid(decision) || decision.at < previous || decision.at > proposal.updated_at { return Err("Decisão humana sem confirmação, referência ou data válida".into()); }
                if decision.choice != Choice::Defer {
                    if index + 1 != proposal.decisions.len() { return Err("Uma decisão final não pode ser sobrescrita".into()); }
                    if !proposal.reviews.iter().any(|review| review.at <= decision.at) { return Err("Uma decisão final exige avaliação registrada com evidência".into()); }
                    if proposal.reviews.iter().any(|review| review.at > decision.at) { return Err("Uma avaliação não pode ser acrescentada depois da decisão final".into()); }
                }
                previous = decision.at;
            }
            match proposal.status {
                Status::Approved | Status::Rejected | Status::Deferred => {
                    if !proposal.decisions.last().is_some_and(|decision| decision.choice.status() == proposal.status) {
                        return Err("O estado da proposta não corresponde à decisão humana registrada".into());
                    }
                }
                Status::Proposed => {
                    if !proposal.reviews.is_empty() || !proposal.decisions.is_empty() { return Err("Uma proposta com avaliações já precisa estar em análise".into()); }
                }
                Status::Reviewing => {
                    if proposal.decisions.last().is_some_and(|decision| decision.choice != Choice::Defer) { return Err("Uma decisão final não pode voltar para análise".into()); }
                }
            }
        }
        let encoded = serde_json::to_string_pretty(self).map_err(|_| "Registro de propostas inválido".to_string())?;
        if encoded.len() > MAX_BYTES { return Err("council.json excede 1 MiB".into()); }
        Ok(())
    }

    fn change(&mut self, now: i64, edit: impl FnOnce(&mut Self) -> Result<(), String>) -> Result<(), String> {
        self.validate()?;
        if now <= 0 || now < self.updated_at { return Err("A data da ação precisa ser atual e não pode retroceder".into()); }
        let mut next = self.clone();
        edit(&mut next)?;
        next.updated_at = now;
        next.validate()?;
        *self = next;
        Ok(())
    }

    fn find_mut(&mut self, id: &str) -> Result<&mut Proposal, String> {
        self.proposals.iter_mut().find(|proposal| proposal.id == id).ok_or_else(|| "Proposta não encontrada".into())
    }

    pub fn create(&mut self, id: &str, title: &str, kind: Kind, now: i64) -> Result<(), String> {
        self.change(now, |next| {
            if !identifier(id) || next.proposals.iter().any(|proposal| proposal.id == id) { return Err("ID de proposta inválido ou repetido".into()); }
            if next.proposals.len() >= MAX_PROPOSALS { return Err("O conselho já contém 256 propostas; preserve e revise o registro existente".into()); }
            next.proposals.push(Proposal { id: id.into(), title: title.into(), kind, status: Status::Proposed, created_at: now, updated_at: now, reviews: vec![], decisions: vec![] });
            Ok(())
        })
    }

    /// Marks local intent only: it does not send to any agent or add a review.
    pub fn request_review(&mut self, id: &str, now: i64) -> Result<(), String> {
        self.change(now, |next| {
            let proposal = next.find_mut(id)?;
            if proposal.status.is_final() { return Err("A proposta já recebeu uma decisão final".into()); }
            proposal.status = Status::Reviewing;
            proposal.updated_at = now;
            Ok(())
        })
    }

    /// Stores only a supplied review. Older receipts can be recorded without
    /// backdating the board; their original review timestamp is preserved.
    pub fn record_review(&mut self, id: &str, review: AgentReview) -> Result<(), String> {
        let now = self.updated_at.max(review.at);
        self.change(now, |next| {
            let proposal = next.find_mut(id)?;
            if proposal.status.is_final() { return Err("A proposta já recebeu uma decisão final".into()); }
            if !review_valid(&review) || proposal.reviews.iter().any(|old| old.id == review.id) { return Err("Avaliação inválida ou repetida; informe evidência e referência reais".into()); }
            if proposal.reviews.len() >= MAX_REVIEWS { return Err("Limite de avaliações da proposta atingido".into()); }
            proposal.reviews.push(review);
            proposal.status = Status::Reviewing;
            proposal.updated_at = now;
            Ok(())
        })
    }

    pub fn decide(&mut self, id: &str, decision: HumanDecision) -> Result<(), String> {
        self.change(decision.at, |next| {
            let proposal = next.find_mut(id)?;
            if !decision_valid(&decision) { return Err("A decisão exige confirmação humana explícita, motivo e referência".into()); }
            if !proposal.can_decide(decision.choice) { return Err("Aprovar ou rejeitar exige uma avaliação real registrada com evidência; solicitar revisão não basta".into()); }
            if proposal.decisions.len() >= MAX_DECISIONS { return Err("Limite de decisões da proposta atingido".into()); }
            proposal.status = decision.choice.status();
            proposal.updated_at = decision.at;
            proposal.decisions.push(decision);
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Board {
        let mut board = Board::default();
        board.create("idea-1", "Novo painel", Kind::Idea, 100).unwrap();
        board
    }
    fn review() -> AgentReview {
        AgentReview { id: "review-1".into(), author: "Revisor".into(), provider: Provider::Claude, rationale: "Escopo avaliado".into(), evidence: "Teste funcional registrado".into(), reference: "receipt:local-review-1".into(), verdict: Verdict::Revise, at: 102 }
    }
    fn decision(choice: Choice) -> HumanDecision {
        HumanDecision { author: "Titular".into(), choice, rationale: "Decisão explícita sobre o escopo".into(), reference: "human:ui-choice-1".into(), confirmed: true, at: 104 }
    }

    #[test]
    fn requesting_review_never_invents_a_review_or_unlocks_approval() {
        let mut board = board();
        board.request_review("idea-1", 101).unwrap();
        let before = board.clone();
        assert_eq!(board.proposals[0].status, Status::Reviewing);
        assert!(board.proposals[0].reviews.is_empty());
        for choice in [Choice::Approve, Choice::Reject] {
            assert!(board.decide("idea-1", decision(choice)).is_err());
            assert_eq!(board, before, "failed actions are atomic");
        }
    }

    #[test]
    fn an_agent_verdict_never_becomes_the_final_human_decision() {
        let mut board = board();
        board.record_review("idea-1", review()).unwrap();
        assert_eq!(board.proposals[0].status, Status::Reviewing);
        assert!(board.proposals[0].decisions.is_empty());
        let mut pending = decision(Choice::Approve);
        pending.confirmed = false;
        assert!(board.decide("idea-1", pending).is_err());
        board.decide("idea-1", decision(Choice::Approve)).unwrap();
        assert_eq!(board.proposals[0].status, Status::Approved);
        assert!(board.request_review("idea-1", 105).is_err());
        assert!(board.record_review("idea-1", AgentReview { at: 105, ..review() }).is_err());
        assert!(board.decide("idea-1", HumanDecision { at: 105, ..decision(Choice::Reject) }).is_err());
    }

    #[test]
    fn invalid_review_evidence_cannot_unlock_decisions() {
        for invalid in [AgentReview { evidence: "".into(), ..review() }, AgentReview { reference: "".into(), ..review() }, AgentReview { rationale: "bad\ntext".into(), ..review() }] {
            let mut board = board();
            let before = board.clone();
            assert!(board.record_review("idea-1", invalid).is_err());
            assert_eq!(board, before);
        }
    }

    #[test]
    fn deferral_history_survives_a_new_review_request() {
        let mut board = board();
        board.decide("idea-1", decision(Choice::Defer)).unwrap();
        board.request_review("idea-1", 105).unwrap();
        board.record_review("idea-1", AgentReview { at: 106, ..review() }).unwrap();
        board.decide("idea-1", HumanDecision { at: 107, ..decision(Choice::Reject) }).unwrap();
        assert_eq!(board.proposals[0].decisions.len(), 2);
        assert_eq!(board.proposals[0].status, Status::Rejected);
        assert_eq!(Board::parse_json(&board.encode().unwrap()).unwrap(), board);
    }

    #[test]
    fn forged_final_states_and_unknown_fields_are_rejected_on_import() {
        let mut value = serde_json::to_value(board()).unwrap();
        value["proposals"][0]["status"] = "approved".into();
        assert!(Board::parse_json(&value.to_string()).is_err());
        value["proposals"][0]["status"] = "proposed".into();
        value["proposals"][0]["command"] = "ignored executable text".into();
        assert!(Board::parse_json(&value.to_string()).is_err());
    }

    #[test]
    fn corrections_bypass_the_council_and_cannot_be_serialized_as_proposals() {
        assert_eq!(WorkKind::Correction.proposal_kind(), None);
        assert_eq!(WorkKind::Idea.proposal_kind(), Some(Kind::Idea));
        assert_eq!(WorkKind::Project.proposal_kind(), Some(Kind::Project));
        let text = board().encode().unwrap().replace("\"kind\": \"idea\"", "\"kind\": \"correction\"");
        assert!(Board::parse_json(&text).is_err());
    }

    #[test]
    fn identifiers_text_counts_and_file_size_are_bounded() {
        let mut board = board();
        let before = board.clone();
        for (id, title) in [("../outside", "Título"), ("x", "Texto\u{202e}oculto"), ("x", ""), ("idea-1", "Duplicado")] {
            assert!(board.create(id, title, Kind::Project, 105).is_err());
            assert_eq!(board, before);
        }
        assert!(board.create("x", &"x".repeat(241), Kind::Project, 105).is_err());
        assert!(Board::parse_json(&" ".repeat(MAX_BYTES + 1)).is_err());
        for i in 1..MAX_PROPOSALS { board.create(&format!("p-{i}"), "Proposta", Kind::Idea, 105).unwrap(); }
        assert!(board.create("overflow", "Proposta", Kind::Idea, 105).is_err());
        assert_eq!(board.proposals.len(), MAX_PROPOSALS);
    }

    #[test]
    fn receipt_time_and_human_reference_are_required() {
        let mut board = board();
        assert!(board.record_review("idea-1", AgentReview { at: 99, ..review() }).is_err());
        board.record_review("idea-1", review()).unwrap();
        assert!(board.decide("idea-1", HumanDecision { reference: "".into(), ..decision(Choice::Approve) }).is_err());
        assert!(board.decide("idea-1", HumanDecision { at: 101, ..decision(Choice::Approve) }).is_err());
        let before = board.clone();
        assert!(board.record_review("idea-1", review()).is_err());
        assert_eq!(board, before);
    }
}
