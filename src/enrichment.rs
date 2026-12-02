//! On-demand content, using OpenCode's existing login and a local source pool.
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap, io::Write, path::PathBuf, process::{Command, Stdio}, sync::OnceLock};
use crate::store::normalize_term;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Candidate {
    pub id: String,
    pub lemma: String,
    pub definition: String,
    pub source: String,
    pub url: String,
    pub license: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub word_id: i64,
    pub surface: String,
    pub context: String,
    pub existing_definition: String,
    pub existing_example: String,
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Content {
    pub lemma: String,
    pub definition: String,
    pub example: String,
    pub source_id: Option<String>,
    #[serde(default)]
    pub presentation: Option<Presentation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Presentation {
    pub surface: String,
    pub definition: String,
    pub example: String,
    pub grammar: Grammar,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Grammar {
    pub part_of_speech: String,
    #[serde(default)] pub tense: String,
    #[serde(default)] pub person: String,
    #[serde(default)] pub gender: String,
    #[serde(default)] pub number: String,
    #[serde(default)] pub infinitive: String,
    #[serde(default)] pub binyan: String,
    #[serde(default)] pub note: String,
}

impl Grammar {
    pub fn label(&self) -> String {
        let mut parts: Vec<String> = [&self.part_of_speech, &self.tense, &self.person,
            &self.gender, &self.number].into_iter().filter(|s| !s.is_empty()).cloned().collect();
        if !self.binyan.is_empty() { parts.push(format!("בִּנְיָן {}", self.binyan)); }
        if !self.infinitive.is_empty() { parts.push(format!("שֵׁם הַפֹּעַל: {}", self.infinitive)); }
        if !self.note.is_empty() { parts.push(self.note.clone()); }
        parts.join(" · ")
    }
}

/// Orthographic comparison permits matres lectionis changes required by
/// standard pointed spelling (הייתה → הָיְתָה), not lexical paraphrases.
pub fn same_wording(plain: &str, pointed: &str) -> bool {
    let a = normalize_term(plain);
    let b = normalize_term(pointed);
    let a: Vec<_> = a.split_whitespace().collect();
    let b: Vec<_> = b.split_whitespace().collect();
    a.len() == b.len() && a.iter().zip(b).all(|(a,b)| {
        let skeleton = |s: &str| s.chars().filter(|c| !matches!(c,'ו'|'י')).collect::<String>();
        a == &b || (skeleton(a).chars().count() >= 2 && skeleton(a) == skeleton(b))
    })
}

fn is_pointed(text: &str) -> bool {
    hebrew_only(text) && text.split_whitespace().all(|word|
        !word.chars().any(|c| ('א'..='ת').contains(&c)) ||
        word.contains("וּ") || word.chars().any(|c| ('\u{05b0}'..='\u{05bb}').contains(&c) || c=='\u{05c7}'))
}

fn validate_presentation(surface: &str, c: &Content) -> Result<()> {
    let Some(p) = &c.presentation else { bail!("Niqqud and grammar are missing from the response"); };
    for (plain, pointed) in [(surface,&p.surface),(&c.definition,&p.definition),(&c.example,&p.example)] {
        if !is_pointed(pointed) || !same_wording(plain,pointed) || pointed.chars().count()>1000 {
            bail!("Pointed text must retain the original wording and include niqqud on each Hebrew word");
        }
    }
    let g = &p.grammar;
    let pos = normalize_term(&g.part_of_speech);
    if !["שם עצם","שם תואר","פועל","תואר הפועל","מילת יחס","מילת קישור","מילת קריאה","כינוי גוף","כינוי","שם מספר","מילת שאלה","מילת שלילה","מילת קיום","מילית","שם פרטי"].iter().any(|v|same_wording(v,&pos)) {
        bail!("Missing or unsupported Hebrew part of speech");
    }
    for text in [&g.part_of_speech,&g.tense,&g.person,&g.gender,&g.number,&g.infinitive,&g.binyan,&g.note] {
        if !text.is_empty() && (!hebrew_only(text) || text.chars().count()>180) { bail!("Grammar must be concise Hebrew text"); }
    }
    if same_wording(&pos,"פועל") && (g.tense.is_empty() || !is_pointed(&g.infinitive) ||
        (["עבר","עתיד","ציווי"].contains(&normalize_term(&g.tense).as_str()) && (g.person.is_empty() || g.number.is_empty()))) {
        bail!("Verb grammar must include tense, person/number when applicable, and a pointed infinitive");
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub content: Content,
    pub session_id: Option<String>,
    pub model: String,
}

pub fn candidates(surface: &str) -> Vec<Candidate> {
    static POOL: OnceLock<HashMap<String, Vec<Candidate>>> = OnceLock::new();
    let pool = POOL.get_or_init(|| {
        #[derive(Deserialize)]
        struct Pool { entries: HashMap<String, Vec<Candidate>> }
        serde_json::from_str::<Pool>(include_str!("../content/dictionary-sources.json"))
            .expect("bundled dictionary must be valid").entries
    });
    pool.get(&normalize_term(surface)).map(|v| v.iter().take(6).cloned().collect()).unwrap_or_default()
}

pub fn hebrew_only(text: &str) -> bool {
    text.chars().any(|c| ('א'..='ת').contains(&c))
        && !text.chars().any(|c| c.is_alphabetic() && !('\u{0590}'..='\u{05ff}').contains(&c))
        && !text.contains(['<', '>'])
}

pub fn validate(request: &Request, response: &Response) -> Result<()> {
    let c = &response.content;
    if response.model != "openai/gpt-6-luna" { bail!("Unexpected generation model"); }
    for text in [&c.lemma, &c.definition, &c.example] {
        if !hebrew_only(text) || text.chars().count() > 500 { bail!("The generated card must contain short Hebrew-only text"); }
    }
    if c.definition.chars().count() < 5 || c.example.split_whitespace().count() < 3 {
        bail!("The generated definition or example is incomplete");
    }
    if let Some(id) = &c.source_id {
        if !request.candidates.iter().any(|v| &v.id == id && v.definition == c.definition) {
            bail!("Dictionary attribution did not match the source text");
        }
    }
    if !request.existing_definition.is_empty() && c.definition != request.existing_definition {
        bail!("The response changed an existing definition");
    }
    if !request.existing_example.is_empty() {
        if c.example != request.existing_example { bail!("The response changed an existing example"); }
    } else if !c.example.split_whitespace().any(|w| normalize_term(w) == normalize_term(&request.surface)) {
        bail!("The example did not use the clicked word");
    }
    validate_presentation(&request.surface,c)?;
    Ok(())
}

pub fn generate(request: &Request) -> Result<Response> {
    let resources = std::env::current_exe().ok().and_then(|p| p.parent()?.parent().map(|p| p.join("Resources/generation")));
    let workspace = resources.filter(|p| p.join("connector.py").exists())
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("generation"));
    let mut child = Command::new("/usr/bin/python3").arg(workspace.join("connector.py"))
        .current_dir(&workspace).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().context("Could not start the OpenCode connector")?;
    child.stdin.take().context("Connector input unavailable")?.write_all(&serde_json::to_vec(request)?)?;
    let output = child.wait_with_output()?;
    if !output.status.success() { bail!("{}", String::from_utf8_lossy(&output.stderr).trim()); }
    let response: Response = serde_json::from_slice(&output.stdout).context("Invalid connector response")?;
    validate(request, &response)?;
    Ok(response)
}

pub fn provenance(request: &Request, response: &Response) -> Value {
    serde_json::json!({"request": request, "response": response,
        "definition_source": request.candidates.iter().find(|c| Some(&c.id) == response.content.source_id.as_ref()),
        "review_status": "model-checked; not human-validated"})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_hebrew_and_false_dictionary_attribution() {
        let request = Request { word_id:1,surface:"תקציב".into(),context:"".into(),existing_definition:"".into(),existing_example:"".into(),candidates:candidates("תקציב") };
        let source = request.candidates.iter().find(|c|c.id=="13421832-n").unwrap();
        let mut response = Response { content:Content { lemma:"תקציב".into(),definition:source.definition.clone(),example:"לפרויקט יש תקציב קטן.".into(),source_id:Some(source.id.clone()),
            presentation:Some(Presentation {surface:"תַּקְצִיב".into(),definition:"סְכוּם כֶּסֶף אֲשֶׁר מֻקְצָב לְמַטָּרָה מְסֻיֶּמֶת".into(),example:"לַפְּרוֹיֶקְט יֵשׁ תַּקְצִיב קָטָן.".into(),grammar:Grammar {part_of_speech:"שֵׁם עֶצֶם".into(),gender:"זָכָר".into(),number:"יָחִיד".into(),..Grammar::default()} }) },session_id:None,model:"openai/gpt-6-luna".into() };
        validate(&request,&response).unwrap();
        response.content.definition = "סכום כסף למטרה מסוימת".into();
        assert!(validate(&request,&response).is_err());
        response.content.source_id = None;
        response.content.example = "A budget is useful".into();
        assert!(validate(&request,&response).is_err());
        response.content.example = "יש לנו כסף מספיק.".into();
        assert!(validate(&request,&response).is_err());
    }

    #[test]
    fn niqqud_requires_all_words_and_verbs_require_infinitive_and_person() {
        let request = Request {word_id:1,surface:"הופיעה".into(),context:"".into(),existing_definition:"".into(),existing_example:"".into(),candidates:vec![]};
        let mut response: Response = serde_json::from_str(include_str!("../content/presentation-demo.json")).unwrap();
        validate(&request,&response).unwrap();
        response.content.presentation.as_mut().unwrap().grammar.infinitive.clear();
        assert!(validate(&request,&response).is_err());
        response.content.presentation.as_mut().unwrap().grammar.infinitive="לְהוֹפִיעַ".into();
        response.content.presentation.as_mut().unwrap().example="עַל המסך הוֹפִיעָה הוֹדָעָה חֲדָשָׁה.".into();
        assert!(validate(&request,&response).is_err());
        assert!(same_wording("הייתה מסוימת","הָיְתָה מְסֻיֶּמֶת"));
        assert!(!same_wording("הופיעה הודעה","הִגִּיעָה אִשָּׁה"));
        assert!(is_pointed("הוּא"),"Shuruq is a vowel, although encoded as vav + dagesh");
        assert!(is_pointed("וּבְכֵן"));
        assert!(!is_pointed("סּפר"),"A consonantal dagesh alone is not a vowel");
    }
}
