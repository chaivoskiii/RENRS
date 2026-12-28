//! Goes through every choice of the demo: no ending can be impossible to reach.
use renrs::{Event, Project};
use std::collections::BTreeSet;

#[test]
fn all_demo_endings_can_be_reached() {
    let project = Project::open(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/demo")).unwrap();
    assert_eq!(project.check().unwrap(), Vec::<String>::new());
    let mut endings = BTreeSet::new();
    let mut pending = vec![Vec::<usize>::new()];
    while let Some(path) = pending.pop() {
        let mut engine = project.engine().unwrap();
        let mut taken = 0;
        loop {
            match engine.next_event().unwrap() {
                Event::Say(d) => {
                    if let Some((_, rest)) = d.text.split_once("Ending: ") {
                        endings.insert(rest.split('.').next().unwrap().to_string());
                    }
                }
                Event::Menu { options, .. } => {
                    let Some(&pick) = path.get(taken) else {
                        pending.extend((0..options.len()).map(|i| [path.clone(), vec![i]].concat()));
                        break;
                    };
                    taken += 1;
                    engine.choose(pick).unwrap();
                }
                Event::Input { .. } => {
                    engine.answer("").unwrap();
                }
                Event::End => break,
                _ => {}
            }
        }
    }
    let expected = ["Behind and in front", "City lights", "Eleven", "Postcard", "Still to come", "The twelfth"];
    assert_eq!(endings.into_iter().collect::<Vec<_>>(), expected);
}
