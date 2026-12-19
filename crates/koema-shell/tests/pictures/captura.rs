//! The capture bar with Foto and with Vídeo marked, the sign of a recording on the Barra de
//! Tarefas and the aviso "Gravação salva", in both built-in Temas over the Plumagem of each: the
//! whole monitor, and the part of it that holds the thing, at its size, as
//! `321-<what>-<tema>.png` and `321-<what>-<tema>-recorte.png`.

use super::super::captura::{Rig, recording_sign};
use super::*;

/// A part of `rgba` (RGBA, `SIZE` wide), `(x, y, width, height)`, saved as `name`.png.
fn crop(camera_dir: &std::path::Path, name: &str, rgba: &[u8], (x, y, w, h): (i32, i32, i32, i32)) {
    let mut part = Vec::with_capacity((w * h * 4) as usize);
    for row in y..y + h {
        let from = ((row * SIZE.0 + x) * 4) as usize;
        part.extend_from_slice(&rgba[from..from + (w * 4) as usize]);
    }
    camera::save(&camera_dir.join(format!("{name}.png")), (w, h), &part);
}

#[test]
#[ignore]
fn pictures_of_the_capture_bar_the_sign_of_the_recording_and_its_aviso_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let dir = std::path::PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
    let mut rig = Rig::new("fotos-captura", &[SIZE]);
    let _app = TestWindow::open(&mut rig.koema_comp, &mut rig.shell, "org.koemaos.TestApp", "Planilha de custos");
    let window = rig.koema_comp.state.space.elements().next().unwrap().clone();
    rig.koema_comp.state.space.map_element(window, (300, 120), false);
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    for (tema, scheme, image) in [
        ("escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ] {
        choose_scheme(&rig.config, scheme);
        std::fs::write(
            rig.config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        rig.koema_comp.state.load_config(&rig.config);
        rig.frames(3000);
        let output = rig.outputs[0].clone();
        let mut take = |rig: &mut Rig, what: &str, region: (i32, i32, i32, i32)| {
            rig.frames(1500);
            let rgba = camera.take(&mut rig.koema_comp.state, &output, &format!("321-{what}-{tema}"));
            crop(&dir, &format!("321-{what}-{tema}-recorte"), &rgba, region);
        };
        rig.point_at(0);
        rig.open_the_bar();
        take(&mut rig, "barra-foto", (140, 520, 1000, 200));
        rig.press("toggle button", "Vídeo");
        rig.bar_where("the switches", |bar| bar.find("toggle button", "Microfone").is_some());
        rig.frames(600);
        take(&mut rig, "barra-video", (140, 520, 1000, 200));
        rig.press("toggle button", "Tela inteira");
        rig.until("the sign", |_, screen| recording_sign(screen).map(|_| ()));
        rig.until("a few seconds counted", |_, screen| {
            recording_sign(screen).filter(|sign| sign.name.contains("00:0")).map(|_| ())
        });
        take(&mut rig, "sinal-gravacao", (780, 640, 500, 80));
        rig.press_sign();
        rig.until("the aviso", |_, screen| {
            let aviso = screen.window("Koema Shell: Gravação salva");
            (!aviso.nodes().is_empty()).then_some(())
        });
        take(&mut rig, "aviso-gravacao", (780, 440, 500, 280));
    }
}
