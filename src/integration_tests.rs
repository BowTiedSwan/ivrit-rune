use crate::{app::{Page, State, now}, ui};
use rune::{Env, Runtime};

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x,y) = rt.find(key).unwrap_or_else(|| panic!("Missing UI control: {key}"));
    rt.pointer_down(x,y);
    rt.pointer_up(x,y);
    for _ in 0..60 { rt.frame(1.0/60.0); }
}

#[test]
fn collected_word_is_hidden_until_flip_then_rating_persists() {
    let mut state = State::load(true).unwrap();
    let response: crate::enrichment::Response = serde_json::from_str(include_str!("../content/presentation-demo.json")).unwrap();
    state.open_story(0);
    state.mark("הופיעה", &response.content.example);
    let request = state.store.claim_enrichment(now()).unwrap().unwrap();
    state.store.finish_enrichment(&request,&response,now()).unwrap();
    state.refresh();
    assert_eq!(state.stats.marked,1);
    assert_eq!(state.stats.due,1);
    state.start_review(false);
    let presentation = state.queue[0].presentation.clone().unwrap();
    let definition = presentation.definition.clone();
    let mut rt = Runtime::new(state,ui::view,(1180.0,820.0),Env::new(true,1.0));
    rt.frame(0.0);
    assert!(!rt.elements().iter().any(|e| e.text.as_deref() == Some(&definition)));
    assert!(!rt.elements().iter().any(|e| e.text.as_deref() == Some(&presentation.grammar.label())));
    click(&mut rt,"review-card");
    assert!(rt.state.revealed);
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some(&definition)));
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some(&presentation.surface)));
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some(&presentation.grammar.label())));
    click(&mut rt,"rate-good");
    assert!(rt.state.page == Page::Complete);
    assert_eq!(rt.state.reviewed,1);
    assert!(rt.state.store.due_cards(now(),8).unwrap().is_empty());
}

#[test]
fn reader_selection_does_not_reveal_definition_and_keeps_context() {
    let mut state = State::load(true).unwrap();
    state.open_story(0);
    let story = &state.stories[0];
    let word = story.target_words[0].clone();
    let context = story.paragraphs.iter().find(|p| p.contains(&word)).unwrap().clone();
    state.mark(&word,&context);
    assert!(state.page == Page::Reader);
    assert!(state.selected.contains(&word));
    let saved = state.store.marked_words().unwrap();
    assert_eq!(saved.len(),1);
    assert_eq!(saved[0].context,context);
    assert!(saved[0].ready,"Every curated target has a Hebrew meaning");
}

#[test]
fn my_words_review_remains_accessible_from_optional_editor() {
    let mut state = State::load(true).unwrap();
    let lexeme = state.store.lexicon().unwrap().remove(0);
    state.mark(&lexeme.lemma,&lexeme.example);
    state.navigate(Page::Words);
    state.edit_word(&lexeme.lemma);
    assert_eq!(state.editor_definition.text,lexeme.definition);
    let mut rt = Runtime::new(state,ui::view,(1180.0,820.0),Env::new(true,1.0));
    rt.frame(0.0);
    click(&mut rt,"editor-review");
    assert!(rt.state.page == Page::Review);
    rt.state.navigate(Page::Words);
    assert!(rt.state.editor_surface.is_none());
}

#[test]
fn revealed_card_updates_when_niqqud_arrives_and_cannot_be_rated_while_pending() {
    let mut state = State::load(true).unwrap();
    let response: crate::enrichment::Response = serde_json::from_str(include_str!("../content/presentation-demo.json")).unwrap();
    state.store.save_definition("he","הופיעה",&response.content.definition,&response.content.example,now()).unwrap();
    state.mark("הופיעה",&response.content.example);
    state.start_review(false);
    let id = state.queue[0].id;
    let mut rt = Runtime::new(state,ui::view,(1180.0,820.0),Env::new(true,1.0));
    rt.frame(0.0);
    click(&mut rt,"review-card");
    rt.state.rate(crate::store::Rating::Good);
    assert_eq!(rt.state.reviewed,0);
    let request = rt.state.store.claim_enrichment(now()).unwrap().unwrap();
    rt.update(|s,_| {
        s.store.finish_enrichment(&request,&response,now()).unwrap();
        s.refresh();
    });
    rt.frame(0.0);
    assert!(rt.state.revealed);
    assert_eq!(rt.state.queue[0].id,id);
    assert!(rt.elements().iter().any(|e|e.text.as_deref()==Some("הוֹפִיעָה")));
}
