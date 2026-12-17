//! The text of iCalendar: lines, folds, escapes, parameters and the files that are not one.

use koema_shell::events::ics::{self, Component, Item, Line, ParseError, ParseErrorKind, escape, unescape};

fn calendar(body: &str) -> Vec<u8> {
    format!("BEGIN:VCALENDAR\n{body}END:VCALENDAR\n").into_bytes()
}

fn value_of(bytes: &[u8], name: &str) -> String {
    let parsed = ics::parse(bytes).expect("a calendar");
    parsed[0]
        .line(name)
        .unwrap_or_else(|| panic!("no {name}"))
        .value
        .clone()
}

#[test]
fn any_end_of_line_reads_the_same() {
    for (name, end) in [("CRLF", "\r\n"), ("LF", "\n"), ("CR", "\r")] {
        let text = ["BEGIN:VCALENDAR", "X-A:um", "X-B:dois", "END:VCALENDAR", ""].join(end);
        let parsed = ics::parse(text.as_bytes()).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(parsed.len(), 1, "{name}");
        assert_eq!(
            parsed[0]
                .lines()
                .map(|line| line.value.as_str())
                .collect::<Vec<_>>(),
            ["um", "dois"],
            "{name}"
        );
    }
    // mixed in one file, a blank line between, no end of line at the end
    let mixed = b"BEGIN:VCALENDAR\r\nX-A:um\n\r\nX-B:dois\rEND:VCALENDAR";
    assert_eq!(ics::parse(mixed).unwrap()[0].lines().count(), 2);
}

#[test]
fn a_folded_line_is_one_line_with_a_space_or_a_tab_to_continue() {
    assert_eq!(
        value_of(&calendar("X-A:um\n dois\n\ttres\n  quatro\n"), "X-A"),
        "umdoistres quatro"
    );
    assert_eq!(
        value_of(b"BEGIN:VCALENDAR\r\nX-A:um\r\n dois\r\nEND:VCALENDAR\r\n", "X-A"),
        "umdois"
    );
}

#[test]
fn a_fold_through_the_middle_of_a_letter_is_undone_before_the_bytes_are_read() {
    // "ã" is C3 A3, and some writers cut after the first
    let text = b"BEGIN:VCALENDAR\r\nX-A:Reuni\xC3\r\n \xA3o\r\nEND:VCALENDAR\r\n";
    assert_eq!(value_of(text, "X-A"), "Reunião");
}

#[test]
fn a_byte_order_mark_and_a_lowercase_file_are_read() {
    let mut text = b"\xEF\xBB\xBF".to_vec();
    text.extend_from_slice(b"begin:vcalendar\nx-a;lang=pt:um\nend:vcalendar\n");
    let parsed = ics::parse(&text).unwrap();
    assert_eq!(parsed[0].name, "VCALENDAR");
    let line = parsed[0].line("X-A").unwrap();
    assert_eq!(line.param("LANG"), Some("pt"));
}

#[test]
fn parameters_may_be_quoted_and_hold_what_ends_a_value() {
    let text =
        calendar("ATTENDEE;CN=\"Silva; Pedro: Jr., o Velho\";ROLE=CHAIR;X-Lista=a,b:mailto:pedro@exemplo\n");
    let parsed = ics::parse(&text).unwrap();
    let line = parsed[0].line("ATTENDEE").unwrap();
    assert_eq!(line.value, "mailto:pedro@exemplo");
    assert_eq!(line.param("CN"), Some("Silva; Pedro: Jr., o Velho"));
    assert_eq!(line.param("role"), Some("CHAIR"));
    assert_eq!(line.param("X-LISTA"), Some("a,b"));
    // written back, the quotes are where they were
    let written = ics::write(&parsed);
    assert!(
        written.contains(
            "ATTENDEE;CN=\"Silva; Pedro: Jr., o Velho\";ROLE=CHAIR;X-LISTA=a,b:mailto:pedr\r\n o@exemplo\r\n"
        ),
        "{written}"
    );
    assert_eq!(ics::parse(written.as_bytes()).unwrap(), parsed);
}

#[test]
fn a_value_may_hold_colons_and_semicolons_and_a_parameter_a_new_value_is_quoted_when_it_must_be() {
    let text = calendar("X-A:http://example.com/a;b:c\n");
    assert_eq!(value_of(&text, "X-A"), "http://example.com/a;b:c");
    let line = Line::new("DTSTART", "20261214T150000")
        .with_param("TZID", "GMT+01:00")
        .with_param("X-P", "simple");
    assert_eq!(line.params[0].value, "\"GMT+01:00\"");
    assert_eq!(line.param("TZID"), Some("GMT+01:00"));
    assert_eq!(line.params[1].value, "simple");
}

#[test]
fn what_is_not_a_property_inside_a_component_is_kept_as_it_came() {
    let text = calendar("X-A:um\numa linha solta\nATTENDEE;RSVP:mailto:a@b\nX-B:dois\n");
    let parsed = ics::parse(&text).unwrap();
    let items = &parsed[0].items;
    assert_eq!(items.len(), 4);
    assert_eq!(items[1], Item::Raw("uma linha solta".into()));
    assert_eq!(items[2], Item::Raw("ATTENDEE;RSVP:mailto:a@b".into()));
    let written = ics::write(&parsed);
    assert!(
        written.contains("\r\numa linha solta\r\nATTENDEE;RSVP:mailto:a@b\r\nX-B:dois\r\n"),
        "{written}"
    );
}

#[test]
fn components_nest_and_two_calendars_in_one_file_are_both_read() {
    let text = b"BEGIN:VCALENDAR\nBEGIN:VEVENT\nBEGIN:VALARM\nACTION:DISPLAY\nEND:VALARM\nEND:VEVENT\nEND:VCALENDAR\n\
                 BEGIN:VCALENDAR\nX-A:2\nEND:VCALENDAR\n";
    let parsed = ics::parse(text).unwrap();
    assert_eq!(parsed.len(), 2);
    let Item::Component(event) = &parsed[0].items[0] else {
        panic!("an event")
    };
    assert_eq!(event.name, "VEVENT");
    let Item::Component(alarm) = &event.items[0] else {
        panic!("an alarm")
    };
    assert_eq!(
        (alarm.name.as_str(), alarm.line("ACTION").unwrap().value.as_str()),
        ("VALARM", "DISPLAY")
    );
}

#[test]
fn text_is_escaped_and_unescaped_by_the_rules_of_the_format() {
    // (the text, how it is written)
    for (text, written) in [
        ("simples", "simples"),
        ("a, b; c", "a\\, b\\; c"),
        ("C:\\pasta\\arquivo", "C:\\\\pasta\\\\arquivo"),
        ("linha 1\nlinha 2", "linha 1\\nlinha 2"),
        ("\n\n", "\\n\\n"),
        ("\\n não é uma quebra", "\\\\n não é uma quebra"),
        ("ação, é ç: 日本語 😀", "ação\\, é ç: 日本語 😀"),
        ("", ""),
    ] {
        assert_eq!(escape(text), written);
        assert_eq!(unescape(written), text);
    }
    // a new line however it came is written the same way
    assert_eq!(escape("a\r\nb\rc"), "a\\nb\\nc");
    // read leniently: a capital N, a letter that needs no escape, a backslash at the end
    assert_eq!(unescape("a\\Nb"), "a\nb");
    assert_eq!(unescape("a\\xb"), "axb");
    assert_eq!(unescape("fim\\"), "fim\\");
    // commas and semicolons nobody escaped stay
    assert_eq!(unescape("Almoço, com a Ana; às 12"), "Almoço, com a Ana; às 12");
}

#[test]
fn lines_are_written_folded_at_75_octets_on_the_edge_of_a_letter() {
    let value: String = "ação 日本語😀 ".repeat(40);
    let mut component = Component::new("VCALENDAR");
    component.push(Line::new("X-LONG", value.clone()));
    component.push(Line::new("X-EXACT", "x".repeat(75 - "X-EXACT:".len())));
    component.push(Line::new("X-OVER", "x".repeat(76 - "X-OVER:".len())));
    let written = ics::write(std::slice::from_ref(&component));
    assert!(written.ends_with("\r\n"));
    assert_eq!(
        written.matches('\n').count(),
        written.matches("\r\n").count(),
        "only CRLF"
    );
    for line in written.split("\r\n").filter(|line| !line.is_empty()) {
        assert!(line.len() <= 75, "{} octets: {line}", line.len());
    }
    // the exact line is not folded, the one octet over is
    assert!(written.contains(&format!("X-EXACT:{}\r\n", "x".repeat(67))));
    assert!(written.contains(&format!("X-OVER:{}\r\n x\r\n", "x".repeat(68))));
    // read again: the same
    let parsed = ics::parse(written.as_bytes()).unwrap();
    assert_eq!(parsed[0].line("X-LONG").unwrap().value, value);
    assert_eq!(parsed[0], component);
}

#[test]
fn what_is_not_a_calendar_says_why_and_where() {
    let bad_utf8 = b"BEGIN:VCALENDAR\nX-A:ok\nX-B:\xFF\xFE\nEND:VCALENDAR\n".to_vec();
    // (the file, the line, the kind)
    let cases: Vec<(Vec<u8>, usize, ParseErrorKind)> = vec![
        (b"so um texto\n".to_vec(), 1, ParseErrorKind::NotCalendar),
        (br#"{"eventos": []}"#.to_vec(), 1, ParseErrorKind::NotCalendar),
        (
            b"BEGIN:VEVENT\nSUMMARY:x\nEND:VEVENT\n".to_vec(),
            1,
            ParseErrorKind::NotCalendar,
        ),
        (
            b"BEGIN:VCALENDAR\nEND:VCALENDAR\nsobra\n".to_vec(),
            3,
            ParseErrorKind::NotCalendar,
        ),
        (
            b"BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nSUMMARY:x\n".to_vec(),
            3,
            ParseErrorKind::Unclosed("VEVENT".into()),
        ),
        (
            b"BEGIN:VCALENDAR\nVERSION:2.0\n".to_vec(),
            1,
            ParseErrorKind::Unclosed("VCALENDAR".into()),
        ),
        (
            b"BEGIN:VCALENDAR\nBEGIN:VEVENT\nEND:VCALENDAR\n".to_vec(),
            3,
            ParseErrorKind::Mismatched {
                open: "VEVENT".into(),
                closed: "VCALENDAR".into(),
            },
        ),
        (
            b"END:VCALENDAR\n".to_vec(),
            1,
            ParseErrorKind::UnexpectedEnd("VCALENDAR".into()),
        ),
        (bad_utf8, 3, ParseErrorKind::NotUtf8),
    ];
    for (bytes, line, kind) in cases {
        let error = ics::parse(&bytes).expect_err(&String::from_utf8_lossy(&bytes));
        assert_eq!(
            error,
            ParseError { line, kind },
            "{}",
            String::from_utf8_lossy(&bytes)
        );
        assert!(!error.text().is_empty());
    }
    // the words say the line
    let error = ics::parse(b"BEGIN:VCALENDAR\nBEGIN:VEVENT\nEND:VCALENDAR\n").unwrap_err();
    assert_eq!(
        error.text(),
        "Linha 3: END:VCALENDAR fecha um componente que não está aberto (o aberto é VEVENT)."
    );
    let error = ics::parse(b"BEGIN:VCALENDAR\nVERSION:2.0\n").unwrap_err();
    assert_eq!(
        error.text(),
        "O componente VCALENDAR, aberto na linha 1, não foi fechado: o arquivo parece cortado."
    );
    assert_eq!(
        ics::parse(b"x\n").unwrap_err().text(),
        "O arquivo não é um calendário iCalendar (.ics)."
    );
}
