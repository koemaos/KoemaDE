//! A made-up catalogue of 60 apps for the tests and the pictures: invented names, texts in
//! Portuguese, icons and screenshots the test draws itself. Nothing in it is a real app, logo or
//! picture, and nothing reads the machine's own catalogue.

use std::{io::Write, path::Path};

use gio::prelude::*;

pub const ORIGIN: &str = "loja-teste";

/// `(name, summary, category, keywords, license, with screenshots)`; the package is the name's slug
/// except for the three of the office suite, which come in one.
const APPS: [(&str, &str, &str, &str, &str, bool); 60] = [
    ("Cantiga", "Toca a sua música", "AudioVideo", "música;player;mp3", "GPL-3.0+", true),
    ("Vozeiro", "Grava a sua voz", "AudioVideo", "gravador;microfone;áudio", "MIT", false),
    ("Cortina", "Edita vídeos sem complicação", "AudioVideo", "vídeo;filme;cortar", "GPL-2.0+", true),
    ("Rádio Sertão", "Ouve rádios do mundo todo", "AudioVideo", "rádio;internet", "", false),
    ("Estúdio Brisa", "Faz música no computador", "AudioVideo", "midi;sintetizador;banda", "GPL-3.0+", true),
    ("Legendar", "Põe legendas nos seus filmes", "AudioVideo", "legenda;filme;vídeo", "MIT", false),
    ("Bancada", "Editor de código leve", "Development", "programar;editor;código", "MIT", true),
    ("Pétala", "Terminal bonito e rápido", "Development", "console;shell", "GPL-3.0+", false),
    ("Lupa de Erros", "Acha o defeito do programa", "Development", "depurador;debug", "GPL-3.0+", false),
    ("Versões", "Guarda a história do seu código", "Development", "git;controle de versão", "GPL-2.0", true),
    ("Esboço de API", "Testa serviços da internet", "Development", "http;rest", "MIT", false),
    ("Compilador Fácil", "Monta programas em C", "Development", "compilar;make", "GPL-3.0+", false),
    ("Tabuada Viva", "Aprende contas brincando", "Education", "matemática;crianças", "GPL-3.0+", true),
    ("Atlas Mundi", "Mapas e países do mundo", "Education", "geografia;mapa", "CC-BY-SA-4.0", true),
    ("Idiomas em Roda", "Treina vocabulário de outras línguas", "Education", "idiomas;vocabulário", "", false),
    ("Sistema Solar Aberto", "Passeia pelos planetas", "Education", "astronomia;espaço", "GPL-3.0+", true),
    ("Teclando", "Aprende a digitar sem olhar", "Education", "digitação;teclado", "MIT", false),
    ("Mesa Química", "Monta moléculas na tela", "Education", "química;átomos", "GPL-2.0+", false),
    ("Tabuleiro", "Xadrez contra o computador", "Game", "xadrez;jogo de tabuleiro", "GPL-3.0+", true),
    ("Quebra-Cabeça Rio", "Monta paisagens de peça em peça", "Game", "puzzle;imagens", "MIT", true),
    ("Corrida de Barcos", "Regata com ventos de verdade", "Game", "corrida;barco;vela", "GPL-3.0+", false),
    ("Palavras Cruzadas", "Passatempo de todo dia", "Game", "palavras;letras", "", false),
    ("Dama Mágica", "A dama de sempre, com um toque a mais", "Game", "damas;tabuleiro", "MIT", false),
    ("Fazendinha", "Cuida de uma horta virtual", "Game", "fazenda;plantar", "GPL-3.0+", true),
    ("Rabiscos", "Desenha com lápis e pincel", "Graphics", "desenho;pintura;caneta", "GPL-3.0+", true),
    ("Fotolab Aurora", "Revela e ajusta suas fotos", "Graphics", "foto;imagem;filtro", "GPL-3.0+", true),
    ("Vetor Ágil", "Desenha figuras que não perdem a nitidez", "Graphics", "vetorial;logotipo", "GPL-2.0+", false),
    ("Lume", "Vê as suas imagens e fotos", "Graphics", "visualizador;galeria", "MIT", false),
    ("Modelagem Pedra", "Esculpe figuras em três dimensões", "Graphics", "3d;modelo", "GPL-3.0+", true),
    ("Paleta", "Escolhe cores e combinações", "Graphics", "cor;tinta", "", false),
    ("Mangue", "Navega pela internet", "Network", "navegador;web;internet", "MPL-2.0", true),
    ("Correio Lagoa", "Lê e escreve seus e-mails", "Network", "email;correio", "GPL-3.0+", true),
    ("Conversa Aberta", "Bate-papo com os amigos", "Network", "chat;mensagens", "GPL-3.0+", false),
    ("Baixador Rio", "Baixa arquivos sem perder nenhum", "Network", "download;transferência", "GPL-2.0+", false),
    ("Sintonia", "Compartilha arquivos grandes", "Network", "torrent;compartilhar", "GPL-3.0+", false),
    ("Ponte Remota", "Usa outro computador de longe", "Network", "acesso remoto;vnc", "", false),
    ("Folhear", "Lê arquivos PDF", "Office", "pdf;documentos;ler", "GPL-2.0+", true),
    ("Caderneta", "Anota o que não pode esquecer", "Office", "notas;lembrete", "MIT", true),
    ("Texto Livre", "Escreve cartas e trabalhos", "Office", "texto;documento;carta", "MPL-2.0", true),
    ("Planilhando", "Faz contas em tabelas", "Office", "planilha;tabela;contas", "MPL-2.0", true),
    ("Apresenta", "Monta apresentações de slides", "Office", "slides;palestra", "MPL-2.0", true),
    ("Contas da Casa", "Controla os gastos da família", "Office", "dinheiro;orçamento", "GPL-3.0+", false),
    ("Astrolábio", "Mostra o céu de onde você está", "Science", "estrelas;céu", "GPL-2.0+", true),
    ("Função", "Desenha gráficos de equações", "Science", "matemática;gráfico", "GPL-3.0+", false),
    ("Molécula", "Estuda estruturas da química", "Science", "química;laboratório", "MIT", false),
    ("Ventania", "Acompanha o tempo e o vento", "Science", "clima;meteorologia", "GPL-3.0+", true),
    ("Genoma Visual", "Explora sequências de DNA", "Science", "biologia;dna", "GPL-3.0+", false),
    ("Lógica", "Calculadora de cientistas", "Science", "calculadora;científica", "MIT", false),
    ("Fôlego", "Mostra o que pesa no computador", "System", "monitor;processos;memória", "GPL-3.0+", true),
    ("Discos Limpos", "Acha o que ocupa espaço", "System", "disco;espaço;limpar", "GPL-3.0+", false),
    ("Backup Maré", "Copia seus arquivos com segurança", "System", "backup;cópia", "GPL-2.0+", true),
    ("Cofre", "Guarda as suas senhas", "System", "senhas;segurança", "GPL-3.0+", true),
    ("Formatar Fácil", "Prepara pendrives e cartões", "System", "pendrive;formatar", "GPL-2.0+", false),
    ("Alvorada", "Escolhe o que abre ao ligar", "System", "inicialização;sessão", "", false),
    ("Relógio Mundo", "Hora de qualquer cidade", "Utility", "horário;fusos", "GPL-3.0+", false),
    ("Calculadora Simples", "As quatro contas e mais um pouco", "Utility", "calcular", "GPL-3.0+", false),
    ("Flagra", "Tira fotos da tela", "Utility", "captura;print;tela", "MIT", true),
    ("Fardo", "Abre e cria arquivos compactados", "Utility", "zip;compactar", "GPL-2.0+", false),
    ("Sino", "Lembretes na hora certa", "Utility", "alarme;lembrar", "GPL-3.0+", false),
    ("Prancheta", "Guarda tudo o que você copia", "Utility", "copiar;colar;histórico", "MIT", false),
];

const INVENTED: [(&str, &str, &str); 8] = [
        ("Folheador", "Lê os seus documentos com calma", "Office"),
        ("Telão", "Toca vídeos de qualquer tipo", "AudioVideo"),
        ("Contador", "Faz as contas do dia a dia", "Utility"),
        ("Mensageiro Ponte", "Fala com quem está longe", "Network"),
        ("Pincel Aurora", "Retoca e desenha imagens", "Graphics"),
        ("Gaveta de Notas", "Guarda as suas ideias", "Office"),
        ("Roda Viva", "Joga com amigos pela rede", "Game"),
        ("Cantinho do Estudo", "Aprende um pouco por dia", "Education"),
    ];

/// The package of an app.
pub fn package(name: &str) -> String {
    match name {
        "Texto Livre" | "Planilhando" | "Apresenta" => "escritorio-lagoa".to_owned(),
        _ => slug(name),
    }
}

/// The name as an id.
pub fn slug(name: &str) -> String {
    {
        name.to_lowercase()
            .chars()
            .map(|c| match c {
                'á' | 'ã' | 'â' | 'à' => 'a',
                'é' | 'ê' => 'e',
                'í' => 'i',
                'ó' | 'õ' | 'ô' => 'o',
                'ú' => 'u',
                'ç' => 'c',
                ' ' => '-',
                c => c,
            })
            .collect()
    }
}

/// The address of a screenshot of `name`, on a host that does not exist.
pub fn screenshot_url(name: &str, n: usize) -> String {
    format!("https://capturas.invalid/{}/{n}.png", slug(name))
}

/// The names of the 60 apps, in the table's order.
pub fn names() -> Vec<&'static str> {
    APPS.iter().map(|app| app.0).collect()
}

/// Colours for the icons and screenshots, by a hash of the name.
fn colour(name: &str, shift: u32) -> [u8; 3] {
    let h = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    let hue = ((h >> 3) + shift) % 360;
    let (s, v) = (0.55f32, 0.85f32);
    let c = v * s;
    let x = c * (1.0 - ((hue as f32 / 60.0) % 2.0 - 1.0).abs());
    let (r, g, b) = match hue / 60 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [((r + m) * 255.0) as u8, ((g + m) * 255.0) as u8, ((b + m) * 255.0) as u8]
}

fn png(path: &Path, width: u32, height: u32, rgba: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(rgba).unwrap();
}

/// A 64 px icon: a rounded square of the app's colour with a white shape of its own inside.
pub fn draw_icon(path: &Path, name: &str) {
    let (top, bottom) = (colour(name, 0), colour(name, 40));
    let kind = name.bytes().fold(0u32, |a, b| a.wrapping_add(b as u32)) % 3;
    let mut pixels = vec![0u8; 64 * 64 * 4];
    for y in 0..64i32 {
        for x in 0..64i32 {
            // the rounded square, radius 14, its edge smoothed by the distance to it
            let (ax, ay) = (((x as f32 + 0.5) - 32.0).abs() - 18.0, ((y as f32 + 0.5) - 32.0).abs() - 18.0);
            let distance = ax.max(0.0).hypot(ay.max(0.0)) + ax.max(ay).min(0.0) - 14.0;
            let cover = (0.5 - distance).clamp(0.0, 1.0);
            if cover == 0.0 {
                continue;
            }
            let t = y as f32 / 63.0;
            let mut px = [0u8; 3];
            for i in 0..3 {
                px[i] = (top[i] as f32 * (1.0 - t) + bottom[i] as f32 * t) as u8;
            }
            let (cx, cy) = (x - 32, y - 32);
            let inside = match kind {
                0 => cx * cx + cy * cy < 11 * 11,
                1 => cx.abs() < 11 && cy.abs() < 11,
                _ => cy > -11 && cy < 11 && cx.abs() < 11 - (cy + 11) / 2,
            };
            if inside {
                px = [255, 255, 255];
            }
            let at = ((y * 64 + x) * 4) as usize;
            pixels[at..at + 4].copy_from_slice(&[px[0], px[1], px[2], (cover * 255.0) as u8]);
        }
    }
    png(path, 64, 64, &pixels);
}

/// A screenshot of a made-up window: a coloured bar, a side panel and some lines.
pub fn draw_screenshot(path: &Path, name: &str, n: usize) {
    let (w, h) = (640usize, 400usize);
    let accent = colour(name, 40 * n as u32);
    let mut pixels = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let px = if y < 36 {
                accent
            } else if x < 150 {
                [235, 237, 241]
            } else if (y / 24) % 2 == 0 && y % 24 < 10 && x > 180 && x < 180 + (60 + ((y / 24) * 53) % 300) {
                [200, 205, 215]
            } else {
                [250, 250, 252]
            };
            let at = (y * w + x) * 4;
            pixels[at..at + 4].copy_from_slice(&[px[0], px[1], px[2], 255]);
        }
    }
    png(path, w as u32, h as u32, &pixels);
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The name of the `n`th invented app of the project's list of Destaques.
pub fn invented(n: usize) -> &'static str {
    INVENTED[n].0
}

/// What the test asks of the catalogue besides the 60 apps.
#[derive(Default, Clone)]
pub struct Options {
    /// The packages of the project's list of Destaques that the catalogue has: invented apps of
    /// these packages are added (the test takes the names from the list, so that nothing here
    /// depends on which apps it holds).
    pub destaques: Vec<String>,
    /// A port nothing listens on: an app whose picture is over `https` there, which fails.
    pub refused_port: Option<u16>,
    /// The port of a listener the test counts connections on: makes the apps that try to reach it
    /// (a screenshot over `http`, markup in a text, one over `https` that is let through).
    pub trap_port: Option<u16>,
    /// Two more apps for the Controle parental: one rated for grown-ups (`jogo-sangrento`) and one
    /// with no rating at all (`sem-classificacao`).
    pub parental: bool,
}

/// Writes the catalogue in `dir`: `xml/loja-teste.xml.gz` and the icons.
pub fn write(dir: &Path, options: &Options) {
    let mut xml = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<components version=\"1.0\" origin=\"{ORIGIN}\">\n");
    let component = |xml: &mut String, id: &str, name: &str, summary: &str, category: &str, keywords: &str, license: &str, shots: Vec<String>, description: &str, package: &str, plain_after_translated: bool| {
        *xml += "<component type=\"desktop-application\">\n";
        *xml += &format!("  <id>{id}.desktop</id>\n");
        // the first name is a translated one, as the real catalogue often has it
        if plain_after_translated {
            *xml += &format!("  <name xml:lang=\"af\">{} af</name>\n  <name xml:lang=\"ar\">{} ar</name>\n", escape(name), escape(name));
        }
        *xml += &format!("  <name>{}</name>\n", name);
        *xml += &format!("  <summary>{}</summary>\n", summary);
        *xml += &format!("  <summary xml:lang=\"en\">{} (English)</summary>\n", escape(&format!("About {id}")));
        *xml += &format!("  <description>\n{description}  </description>\n");
        *xml += &format!("  <pkgname>{package}</pkgname>\n");
        *xml += &format!("  <icon type=\"cached\" width=\"64\" height=\"64\">{id}.png</icon>\n  <icon type=\"stock\">{id}</icon>\n");
        *xml += &format!("  <categories><category>{category}</category></categories>\n");
        *xml += "  <keywords>";
        for k in keywords.split(';') {
            *xml += &format!("<keyword>{k}</keyword>");
        }
        *xml += "</keywords>\n";
        if !license.is_empty() {
            *xml += &format!("  <project_license>{license}</project_license>\n");
        }
        *xml += &format!("  <url type=\"homepage\">https://{id}.invalid/</url>\n");
        *xml += &format!("  <developer id=\"invalid.{id}\"><name>Oficina {}</name></developer>\n", escape(name));
        if !shots.is_empty() {
            *xml += "  <screenshots>\n";
            for (n, url) in shots.iter().enumerate() {
                let kind = if n == 0 { " type=\"default\"" } else { "" };
                *xml += &format!("    <screenshot{kind}><caption>Tela {}</caption><image type=\"source\" width=\"640\" height=\"400\">{url}</image></screenshot>\n", n + 1);
            }
            *xml += "  </screenshots>\n";
        }
        *xml += "  <releases>\n    <release version=\"2.1.0\" timestamp=\"1765000000\"><description><ul><li>Ficou mais rápido para abrir.</li><li>Corrigimos um erro ao salvar.</li></ul></description></release>\n    <release version=\"2.0.0\" timestamp=\"1750000000\"/>\n  </releases>\n";
        *xml += "  <content_rating type=\"oars-1.1\"><content_attribute id=\"violence-cartoon\">mild</content_attribute></content_rating>\n";
        *xml += "</component>\n";
    };
    for (i, (name, summary, category, keywords, license, shots)) in APPS.iter().enumerate() {
        let id = slug(name);
        let description = format!(
            "    <p>{name} {summary_lower}. É simples de usar e abre na hora.</p>\n    <p>Feito para quem não quer perder tempo com configurações.</p>\n    <ul><li>Fácil para quem nunca usou</li><li>Funciona sem internet</li><li>Textos claros e botões grandes</li></ul>\n",
            summary_lower = summary.to_lowercase()
        );
        let screenshots = if *shots || every_app_has_screenshots() { (1..=2 + i % 2).map(|n| screenshot_url(name, n)).collect() } else { Vec::new() };
        component(&mut xml, &id, name, summary, category, keywords, license, screenshots, &description, &package(name), i % 7 == 0);
        draw_icon(&dir.join("icons").join(ORIGIN).join("64x64").join(format!("{id}.png")), name);
    }
    // invented apps for the packages of the list, as in the real catalogue
    for (package, (name, summary, category)) in options.destaques.iter().zip(INVENTED) {
        let id = slug(name);
        let description = "    <p>Um aplicativo inventado para os testes.</p>\n";
        component(&mut xml, &id, name, summary, category, "teste", "MIT", vec![screenshot_url(name, 1)], description, package, false);
        draw_icon(&dir.join("icons").join(ORIGIN).join("64x64").join(format!("{id}.png")), name);
    }
    if options.parental {
        let raw = |id: &str, name: &str, summary: &str, rating: &str| {
            format!(
                "<component type=\"desktop-application\"><id>{id}.desktop</id><name>{name}</name><summary>{summary}</summary>\
                 <pkgname>{id}</pkgname><icon type=\"cached\" width=\"64\" height=\"64\">{id}.png</icon>\
                 <categories><category>Game</category></categories>{rating}</component>\n"
            )
        };
        xml += &raw(
            "jogo-sangrento",
            "Jogo Sangrento",
            "Tiros e sangue para gente grande",
            "<content_rating type=\"oars-1.1\"><content_attribute id=\"violence-realistic\">intense</content_attribute></content_rating>",
        );
        xml += &raw("sem-classificacao", "Sem Classificacao", "Ninguém disse para quem serve", "");
        for id in ["jogo-sangrento", "sem-classificacao"] {
            draw_icon(&dir.join("icons").join(ORIGIN).join("64x64").join(format!("{id}.png")), id);
        }
    }
    if let Some(port) = options.trap_port {
        // one over `http` (never asked for), one over `https` to the counter (asked for only by its
        // own page), and markup everywhere a text can have it
        let markup = format!(
            "    <p>Veja <a href=\"http://127.0.0.1:{port}/link\">este link</a> e <b>negrito</b> <img src=\"http://127.0.0.1:{port}/imagem.png\"/> aqui.</p>\n"
        );
        component(&mut xml, "armadilha-http", "Armadilha Http", "Uma <b>captura</b> pela porta aberta", "Utility", "armadilha", "MIT",
            vec![format!("http://127.0.0.1:{port}/captura.png")], &markup, "armadilha-http", false);
        component(&mut xml, "armadilha-https", "Armadilha Https", "Captura por https", "Utility", "armadilha", "MIT",
            vec![format!("https://127.0.0.1:{port}/captura.png")], &markup, "armadilha-https", false);
        // the component type `desktop`, an id with no `.desktop`, a remote icon and a thumbnail
        // of the trap's, which are never asked for
        xml += &format!(
            "<component type=\"desktop\"><id>sem-sufixo</id><name>Sem Sufixo</name><summary>Id sem ponto desktop</summary>\
             <pkgname>sem-sufixo</pkgname><icon type=\"remote\">http://127.0.0.1:{port}/icone.png</icon>\
             <icon type=\"cached\" width=\"64\" height=\"64\">sem-sufixo.png</icon>\
             <screenshots><screenshot type=\"default\"><image type=\"thumbnail\" width=\"112\" height=\"63\">http://127.0.0.1:{port}/mini.png</image>\
             <image type=\"source\" width=\"640\" height=\"400\">http://127.0.0.1:{port}/grande.png</image></screenshot></screenshots>\
             <categories><category>Utility</category></categories></component>\n"
        );
        draw_icon(&dir.join("icons").join(ORIGIN).join("64x64").join("sem-sufixo.png"), "sem-sufixo");
        for id in ["armadilha-http", "armadilha-https"] {
            draw_icon(&dir.join("icons").join(ORIGIN).join("64x64").join(format!("{id}.png")), id);
        }
    }
    if let Some(port) = options.refused_port {
        component(&mut xml, "armadilha-recusada", "Armadilha Recusada", "Foto que não vem", "Utility", "armadilha", "MIT",
            vec![format!("https://127.0.0.1:{port}/captura.png")], "    <p>Uma foto que a rede nega.</p>\n", "armadilha-recusada", false);
        draw_icon(&dir.join("icons").join(ORIGIN).join("64x64").join("armadilha-recusada.png"), "armadilha-recusada");
    }
    xml += "</components>\n";
    write_gz(&dir.join("xml/loja-teste.xml.gz"), &xml);
}

/// `text` gzipped into `path`, as the catalogue's files are.
pub fn write_gz(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = gio::File::for_path(path);
    let output = file.replace(None, false, gio::FileCreateFlags::NONE, gio::Cancellable::NONE).unwrap();
    let gzip = gio::ZlibCompressor::new(gio::ZlibCompressorFormat::Gzip, -1);
    let output = gio::ConverterOutputStream::new(&output, &gzip);
    let mut write = output.clone().into_write();
    write.write_all(text.as_bytes()).unwrap();
    output.close(gio::Cancellable::NONE).unwrap();
}

/// The screenshots of every app of the table, drawn where the Loja keeps what it fetched:
/// `<cache>/koema-loja/screenshots/<sha256 of the address>`.
pub fn cache_screenshots(cache: &Path) {
    for (i, (name, .., shots)) in APPS.iter().enumerate() {
        if *shots {
            for n in 1..=2 + i % 2 {
                let url = screenshot_url(name, n);
                let sum = glib::compute_checksum_for_string(glib::ChecksumType::Sha256, &url);
                draw_screenshot(&cache.join("koema-loja/screenshots").join(sum.unwrap().as_str()), name, n);
            }
        }
    }
}

/// By hand, for the measure of the memory over many pages: `KOEMA_MEDIDA_TODAS=1` gives every app screenshots.
fn every_app_has_screenshots() -> bool {
    std::env::var_os("KOEMA_MEDIDA_TODAS").is_some()
}

/// The apps that have screenshots, in the table's order.
pub fn names_with_screenshots() -> Vec<&'static str> {
    APPS.iter().filter(|app| app.5 || every_app_has_screenshots()).map(|app| app.0).collect()
}

/// The screenshots of the first `apps` apps that have them, each one 2560 x 1440 (14 MB once
/// decoded), where the Loja keeps what it fetched: a page of real screenshots is that heavy.
pub fn cache_big_screenshots(cache: &Path, apps: usize) {
    for (i, (name, .., shots)) in APPS.iter().enumerate().filter(|(_, app)| app.5 || every_app_has_screenshots()).take(apps) {
        let _ = shots;
        for n in 1..=2 + i % 2 {
            let (w, h) = (2560usize, 1440usize);
            let accent = colour(name, 40 * n as u32);
            let mut pixels = vec![0u8; w * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let block = ((x / 40 + y / 40 + n) % 7) as u8 * 12;
                    let at = (y * w + x) * 4;
                    pixels[at..at + 4].copy_from_slice(&[accent[0].wrapping_add(block), accent[1].wrapping_add((x / 10) as u8), accent[2].wrapping_add((y / 10) as u8), 255]);
                }
            }
            let url = screenshot_url(name, n);
            let sum = glib::compute_checksum_for_string(glib::ChecksumType::Sha256, &url);
            png(&cache.join("koema-loja/screenshots").join(sum.unwrap().as_str()), w as u32, h as u32, &pixels);
        }
    }
}
