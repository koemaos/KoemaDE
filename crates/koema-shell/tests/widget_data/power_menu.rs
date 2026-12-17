//! "Dados dos widgets": the power menu at the foot of the Ajustes rápidos, fed what logind
//! would answer.

use koema_shell::power_menu::{Action, Can, Session, allowed, can, question, shown};

const FREE: Option<[Can; 3]> = Some([Can::Free; 3]);
/// A Koema Comp that quits and locks; one that only quits; an older one, which does neither.
const BOTH: Session = Session {
    can_quit: true,
    can_lock: true,
};
const QUITS: Session = Session {
    can_quit: true,
    can_lock: false,
};
const OLD: Session = Session {
    can_quit: false,
    can_lock: false,
};

#[test]
fn only_yes_is_free() {
    assert_eq!(can("yes"), Can::Free);
    assert_eq!(can("challenge"), Can::NeedsPassword);
    for answer in ["no", "na", "inhibited", "inhibitor-blocked", "", "YES"] {
        assert_eq!(can(answer), Can::No, "{answer}");
    }
}

#[test]
fn the_row_offers_what_is_free_and_says_why_not_the_rest() {
    let all = shown(FREE, BOTH, None);
    assert!(all.available && all.why.is_empty() && all.error.is_none());
    let labels: Vec<&str> = all.buttons.iter().map(|button| button.label.as_str()).collect();
    assert_eq!(labels, ["Bloquear", "Suspender", "Reiniciar", "Desligar", "Sair"]);
    assert!(
        all.buttons
            .iter()
            .all(|button| button.sensitive && button.why.is_empty())
    );
    // every icon is symbolic, and suspending, which not every icon theme draws, has others to fall to
    let icons = |n: usize| all.buttons[n].icons;
    assert!((0..5).all(|n| icons(n).iter().all(|icon| icon.ends_with("-symbolic"))));
    assert!(icons(1).len() > 1);

    // an older Koema Comp, which does not take the request to quit: no button for it
    // nor does it lock: that button stays, dimmed, and says why
    let old = shown(FREE, OLD, None);
    assert_eq!(old.buttons.len(), 4);
    assert_eq!(old.buttons[0].action, Action::Lock);
    assert!(!old.buttons[0].sensitive);
    assert_eq!(
        old.buttons[0].why,
        "O bloqueio de tela não está disponível nesta sessão"
    );
    assert!(!allowed(FREE, QUITS, Action::Lock) && allowed(FREE, BOTH, Action::Lock));
    assert!(old.buttons.iter().all(|button| button.action != Action::Quit));
    assert!(!allowed(FREE, OLD, Action::Quit) && allowed(FREE, QUITS, Action::Quit));

    let some = Some([Can::No, Can::NeedsPassword, Can::Free]);
    let mixed = shown(some, BOTH, None);
    let state: Vec<(bool, &str)> = (mixed.buttons.iter())
        .map(|button| (button.sensitive, button.why.as_str()))
        .collect();
    assert_eq!(
        state,
        [
            (true, ""),
            (false, "O sistema não permite esta ação agora"),
            (false, "Esta ação pede a senha de administrador"),
            (true, ""),
            (true, ""),
        ]
    );
    assert!(!allowed(some, BOTH, Action::Suspend) && !allowed(some, BOTH, Action::Restart));
    assert!(allowed(some, BOTH, Action::PowerOff));
}

#[test]
fn without_logind_the_whole_row_is_dimmed_and_says_so() {
    let absent = shown(None, QUITS, None);
    assert!(!absent.available);
    assert_eq!(absent.why, "O serviço de sessão (logind) não está rodando");
    assert_eq!(absent.buttons.len(), 5, "still there, dimmed");
    assert!(absent.buttons.iter().all(|button| !button.sensitive));
    for action in [Action::Suspend, Action::Restart, Action::PowerOff, Action::Quit] {
        assert!(!allowed(None, QUITS, action));
    }
    // locking is Koema Comp's, which asks the system itself: it does not wait for logind's answer here
    assert!(allowed(None, BOTH, Action::Lock));
}

#[test]
fn all_but_suspending_ask_first_and_a_long_error_is_cut() {
    assert_eq!(question(Action::Suspend), None);
    assert_eq!(question(Action::Lock), None, "done at the click");
    assert_eq!(question(Action::Restart).as_deref(), Some("Reiniciar agora?"));
    assert_eq!(question(Action::PowerOff).as_deref(), Some("Desligar agora?"));
    assert_eq!(question(Action::Quit).as_deref(), Some("Sair agora?"));
    let long = "x".repeat(500);
    let cut = shown(FREE, BOTH, Some(&long)).error.unwrap();
    assert!(cut.chars().count() < 250 && cut.ends_with('…'));
}
