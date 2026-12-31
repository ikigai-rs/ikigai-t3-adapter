//! The ledgers T3 is shown: what gonk lists, each with its code.

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use crate::codes::{CodeFile, LeftOut, Plan};
use crate::gonk::{Comments, Gonk, GonkError, GonkState, Inventory, Items, State, Team, Unwritten};
use crate::items::{Ask, CommentPage, Item, Page};
use crate::text::log;

/// gonk's list, read anew for every request, so a changed grant shows at the next one.
pub struct Ledgers<I> {
    gonk: I,
    codes: CodeFile,
    /// What is left out now and has been said, so that each is said once and not at every request.
    said: Mutex<BTreeSet<LeftOut>>,
}

impl<I: Inventory> Ledgers<I> {
    pub fn new(gonk: I, codes: CodeFile) -> Ledgers<I> {
        Ledgers {
            gonk,
            codes,
            said: Mutex::default(),
        }
    }

    /// The first look, before T3 is answered. `Ok(Err(_))` is a gonk that could not be read, which
    /// is no reason not to start. `Err` is a reason: a codes file that cannot be used, or ledgers
    /// whose names make one code, which only a person can settle.
    pub fn start(&self) -> Result<Result<Plan, GonkError>, String> {
        // First, because a damaged file must stop the start whether or not gonk answers.
        self.codes.load()?;
        let names = match self.names() {
            Ok(names) => names,
            Err(why) => return Ok(Err(why)),
        };
        let plan = self.codes.settle(&names, no_collision)?;
        *self.said() = plan.left_out.iter().cloned().collect();
        Ok(Ok(plan))
    }

    /// What [`start`](Self::start) would find, with nothing written.
    pub fn look(&self) -> Result<Plan, String> {
        let codes = self.codes.load()?;
        let names = self.names().map_err(|why| why.in_full())?;
        let plan = crate::codes::plan(&codes, &names);
        no_collision(&plan)?;
        Ok(plan)
    }

    /// The ledgers gonk lists. Every caller writes nothing when this fails.
    fn names(&self) -> Result<BTreeSet<String>, GonkError> {
        self.gonk.names().map(|names| names.into_iter().collect())
    }

    fn said(&self) -> std::sync::MutexGuard<'_, BTreeSet<LeftOut>> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Ledgers whose names make one code stop the start: whichever got it first would keep it for good.
fn no_collision(plan: &Plan) -> Result<(), String> {
    let collisions: Vec<String> = plan
        .left_out
        .iter()
        .filter(|left_out| matches!(left_out, LeftOut::Collision { .. }))
        .map(LeftOut::to_string)
        .collect();
    if collisions.is_empty() {
        Ok(())
    } else {
        Err(collisions.join(" "))
    }
}

impl<I: Inventory + Items + Comments + GonkState> Gonk for Ledgers<I> {
    fn teams(&self) -> Result<Vec<Team>, GonkError> {
        let names = self.names()?;
        let plan = self
            .codes
            .settle(&names, |_| Ok(()))
            .map_err(GonkError::new)?;
        let left_out: BTreeSet<LeftOut> = plan.left_out.into_iter().collect();
        let before = std::mem::replace(&mut *self.said(), left_out.clone());
        for new in left_out.difference(&before) {
            log(&new.to_string());
        }
        let team = |(ledger, code)| Team { ledger, code };
        Ok(plan.shown.into_iter().map(team).collect())
    }
}

impl<I: GonkState> GonkState for Ledgers<I> {
    fn set_state(
        &self,
        ledger: &str,
        item: &str,
        state: State,
        viewer: &str,
    ) -> Result<(), Unwritten> {
        self.gonk.set_state(ledger, item, state, viewer)
    }
}

impl<I: Inventory + Items> Items for Ledgers<I> {
    fn labels(&self, ledger: &str, limit: usize) -> Result<Vec<String>, GonkError> {
        self.gonk.labels(ledger, limit)
    }

    fn page(&self, ask: &Ask) -> Result<Page, GonkError> {
        self.gonk.page(ask)
    }

    fn item(&self, ledger: &str, id: &str) -> Result<Option<Item>, GonkError> {
        self.gonk.item(ledger, id)
    }

    fn comments(
        &self,
        ledger: &str,
        item: &str,
        before: &str,
        limit: usize,
    ) -> Result<CommentPage, GonkError> {
        self.gonk.comments(ledger, item, before, limit)
    }
}

impl<I: Inventory + Items + Comments> Comments for Ledgers<I> {
    fn comment(&self, ledger: &str, item: &str, text: &str) -> Result<(), Unwritten> {
        self.gonk.comment(ledger, item, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A gonk that lists what the test says, or fails.
    struct Fake(Mutex<Result<Vec<String>, GonkError>>);

    impl GonkState for Fake {
        fn set_state(&self, _: &str, _: &str, _: State, _: &str) -> Result<(), Unwritten> {
            unreachable!()
        }
    }

    impl Inventory for Fake {
        fn names(&self) -> Result<Vec<String>, GonkError> {
            self.0.lock().unwrap().clone()
        }
    }

    impl Items for Fake {
        fn labels(&self, _: &str, _: usize) -> Result<Vec<String>, GonkError> {
            unreachable!("these tests list ledgers only")
        }

        fn page(&self, _: &Ask) -> Result<Page, GonkError> {
            unreachable!("these tests list ledgers only")
        }

        fn item(&self, _: &str, _: &str) -> Result<Option<Item>, GonkError> {
            unreachable!("these tests list ledgers only")
        }

        fn comments(&self, _: &str, _: &str, _: &str, _: usize) -> Result<CommentPage, GonkError> {
            unreachable!("these tests list ledgers only")
        }
    }

    impl Comments for Fake {
        fn comment(&self, _: &str, _: &str, _: &str) -> Result<(), Unwritten> {
            unreachable!("these tests list ledgers only")
        }
    }

    struct Scene {
        _home: tempfile::TempDir,
        ledgers: Ledgers<Fake>,
    }

    impl Scene {
        fn new(names: &[&str]) -> Scene {
            let home = tempfile::tempdir().unwrap();
            let codes = CodeFile::in_home(home.path());
            let scene = Scene {
                _home: home,
                ledgers: Ledgers::new(Fake(Mutex::new(Ok(Vec::new()))), codes),
            };
            scene.lists(names);
            scene
        }

        fn lists(&self, names: &[&str]) {
            let names = names.iter().map(|name| name.to_string()).collect();
            *self.ledgers.gonk.0.lock().unwrap() = Ok(names);
        }

        fn fails(&self) {
            *self.ledgers.gonk.0.lock().unwrap() = Err(GonkError::new("gonk is down.".to_string()));
        }

        fn shown(&self) -> Vec<String> {
            let teams = self.ledgers.teams().unwrap();
            teams.into_iter().map(|team| team.code).collect()
        }

        fn file(&self) -> Option<String> {
            std::fs::read_to_string(self.ledgers.codes.path()).ok()
        }
    }

    #[test]
    fn a_collision_stops_the_start_and_writes_nothing() {
        let scene = Scene::new(&["fine", "my-app", "my_app"]);
        let says = "`my-app` and `my_app` are not shown: their names make the same code, MYAPP. \
                    Give one of them another with `ikigai-t3-adapter code set my-app <CODE>`.";
        assert_eq!(scene.ledgers.start(), Err(says.to_string()));
        assert_eq!(scene.ledgers.look(), Err(says.to_string()));
        assert_eq!(scene.file(), None);

        // Also when there is no other ledger, and so nothing new to write.
        scene.lists(&["my-app", "my_app"]);
        assert_eq!(scene.ledgers.start(), Err(says.to_string()));
        scene.lists(&["fine", "my-app", "my_app"]);

        scene.ledgers.codes.set("my-app", "APP").unwrap();
        assert!(scene.ledgers.start().unwrap().is_ok());
        assert_eq!(scene.shown(), ["FINE", "APP", "MYAPP"]);
    }

    #[test]
    fn a_collision_that_appears_later_is_left_out_and_said_once() {
        let scene = Scene::new(&["fine"]);
        assert!(scene.ledgers.start().unwrap().is_ok());
        scene.lists(&["fine", "my-app", "my_app"]);
        assert_eq!(scene.shown(), ["FINE"]);
        // One line for the two of them, and it is not new the second time.
        assert_eq!(scene.ledgers.said().len(), 1);
        assert_eq!(scene.shown(), ["FINE"]);
        assert_eq!(scene.ledgers.said().len(), 1);
        // One that would take a code already given is left out too.
        scene.lists(&["f-ine", "fine"]);
        assert_eq!(scene.shown(), ["FINE"]);
    }

    #[test]
    fn a_failed_read_stops_nothing_and_changes_no_code() {
        let scene = Scene::new(&["my-app"]);
        assert!(scene.ledgers.start().unwrap().is_ok());
        let before = scene.file();
        assert!(before.is_some());
        scene.fails();
        let down = GonkError::new("gonk is down.".to_string());
        assert_eq!(scene.ledgers.start(), Ok(Err(down.clone())));
        assert_eq!(scene.ledgers.teams(), Err(down));
        assert_eq!(scene.file(), before);
        scene.lists(&["my-app"]);
        assert_eq!(scene.shown(), ["MYAPP"]);
        assert_eq!(scene.file(), before);
    }

    #[test]
    fn a_damaged_codes_file_stops_the_start_even_when_gonk_is_down() {
        let scene = Scene::new(&[]);
        scene.fails();
        let path = scene.ledgers.codes.path();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "nonsense").unwrap();
        assert!(scene
            .ledgers
            .start()
            .unwrap_err()
            .contains("cannot be used"));
        assert_eq!(scene.file().unwrap(), "nonsense");
    }

    #[test]
    fn looking_gives_no_code_away() {
        let scene = Scene::new(&["my-app"]);
        let plan = scene.ledgers.look().unwrap();
        assert_eq!(plan.new.len(), 1);
        assert_eq!(scene.file(), None);
    }
}
