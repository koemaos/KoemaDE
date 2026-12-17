//! "Configuração e Temas": the Moldura's corners and shadow and the
//! initial Áreas de Trabalho in `koema-comp.toml`, and the general strength of the Desfoque in
//! `shell.toml`.

use std::path::PathBuf;

use koema_config::{
    koema_comp::{Frame, KoemaComp, Workspaces},
    load,
    shell::Shell,
};

fn config_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("config-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn without_the_keys_the_moldura_and_the_areas_are_as_before() {
    let config = KoemaComp::default();
    assert_eq!(
        config.frame,
        Frame {
            corner_radius: 8,
            shadow: true
        }
    );
    assert_eq!(config.workspaces, Workspaces { initial: 1 });
}

#[test]
fn the_file_sets_the_corners_the_shadow_and_the_initial_areas() {
    let dir = config_dir("frame-and-areas");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[frame]\ncorner_radius = 0\nshadow = false\n\n[workspaces]\ninitial = 4\n",
    )
    .unwrap();
    let loaded = load(&dir, &KoemaComp::default());
    assert_eq!(loaded.errors, vec![]);
    assert_eq!(
        loaded.config.frame,
        Frame {
            corner_radius: 0,
            shadow: false
        }
    );
    assert_eq!(loaded.config.workspaces, Workspaces { initial: 4 });
}

#[test]
fn a_value_out_of_range_is_an_error_of_its_key_which_keeps_the_value_in_force() {
    let dir = config_dir("frame-and-areas-invalid");
    let file = dir.join("koema-comp.toml");
    let in_force = KoemaComp {
        frame: Frame {
            corner_radius: 4,
            shadow: false,
        },
        workspaces: Workspaces { initial: 3 },
        ..KoemaComp::default()
    };
    std::fs::write(
        &file,
        "[frame]\ncorner_radius = 17\nshadow = \"no\"\n[workspaces]\ninitial = 0\n",
    )
    .unwrap();
    let loaded = load(&dir, &in_force);
    assert_eq!(loaded.config, in_force);
    let errors: Vec<_> = loaded
        .errors
        .iter()
        .map(|e| (e.line, e.reason.as_str()))
        .collect();
    assert_eq!(
        errors,
        [
            (Some(2), "corner_radius: precisa ser um número inteiro de 0 a 16"),
            (Some(3), "shadow: precisa ser true ou false"),
            (Some(5), "initial: precisa ser um número inteiro de 1 a 10"),
        ]
    );

    std::fs::write(&file, "[frame]\ncorner_radius = -1\n[workspaces]\ninitial = 11\n").unwrap();
    assert_eq!(load(&dir, &in_force).errors.len(), 2);
}

#[test]
fn the_desfoque_strength_is_from_0_to_1_and_1_without_the_key() {
    let dir = config_dir("shell-blur-strength");
    let file = dir.join("shell.toml");
    assert_eq!(load(&dir, &Shell::default()).config.blur_strength, 1.0);

    // whole numbers too, as `0` turns it off
    for (text, strength) in [
        ("blur_strength = 0\n", 0.0),
        ("blur_strength = 0.25\n", 0.25),
        ("blur_strength = 1\n", 1.0),
    ] {
        std::fs::write(&file, text).unwrap();
        let loaded = load(&dir, &Shell::default());
        assert_eq!(loaded.errors, vec![], "{text}");
        assert_eq!(loaded.config.blur_strength, strength, "{text}");
    }

    let in_force = Shell {
        blur_strength: 0.5,
        ..Shell::default()
    };
    for text in [
        "blur_strength = 1.5\n",
        "blur_strength = -0.1\n",
        "blur_strength = nan\n",
        "blur_strength = \"forte\"\n",
    ] {
        std::fs::write(&file, text).unwrap();
        let loaded = load(&dir, &in_force);
        assert_eq!(loaded.config, in_force, "{text}");
        let reasons: Vec<_> = loaded
            .errors
            .iter()
            .map(|e| (e.line, e.reason.as_str()))
            .collect();
        assert_eq!(
            reasons,
            [(Some(1), "blur_strength: precisa ser um número de 0 a 1")],
            "{text}"
        );
    }
}
