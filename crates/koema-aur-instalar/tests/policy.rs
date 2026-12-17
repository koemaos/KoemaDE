//! The polkit policy of the helper: the password every time, for the one program.

#[test]
fn the_policy_asks_the_password_each_time_for_this_program_only() {
    let policy = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../koema-loja/data/org.koema.loja.aur.policy")).unwrap();
    for key in ["allow_any", "allow_inactive", "allow_active"] {
        assert!(policy.contains(&format!("<{key}>auth_admin</{key}>")), "{key}");
    }
    assert!(!policy.contains("_keep>") && !policy.contains("<allow_active>yes"), "the password must not be kept");
    assert!(policy.contains(r#"<action id="org.koema.loja.aur">"#));
    assert!(policy.contains(r#"<annotate key="org.freedesktop.policykit.exec.path">/usr/lib/koema/koema-aur-instalar</annotate>"#));
    assert!(policy.contains(r#"xml:lang="pt_BR""#) && policy.contains(r#"xml:lang="es""#));
}
