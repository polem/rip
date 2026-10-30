use rip_core::Criteria;
use rip_core::photo::criteria;

fn texts(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|t| t.to_string()).collect()
}

#[test]
fn a_back_sleeve_gives_its_catalogue_number_marked_year_and_printed_barcode() {
    let back = "Side One\n\
                1. Opening 4:12\n\
                Recorded at Abbey Road, 1993\n\
                LC 0309\n\
                Cat. No.: STR-12345\n\
                ℗ 1994 Strictly Records Ltd.\n\
                5 099749 123458";

    let found = criteria(&texts(&[back]), &[]);

    assert_eq!(
        found,
        Criteria {
            barcode: Some("5099749123458".to_string()),
            catalogue_number: Some("STR-12345".to_string()),
            year: Some("1994".to_string()),
            ..Criteria::default()
        }
    );
}

#[test]
fn the_label_s_code_wins_over_the_sleeve_s_and_a_scanned_barcode_over_the_text() {
    let sleeve = "Distributed by PIAS\nMS 9\n0 42284 63262 1";
    let label = "SIDE A\n45 RPM\nSTEREO\nXL-123\n2003";

    let found = criteria(
        &texts(&[sleeve, label]),
        &["5012345678901".to_string(), "5012345678900".to_string()],
    );

    assert_eq!(found.catalogue_number.as_deref(), Some("XL-123"));
    assert_eq!(found.barcode.as_deref(), Some("5012345678900"));
    assert_eq!(found.year.as_deref(), Some("2003"));
}

#[test]
fn a_code_with_a_format_in_the_middle_is_read_whole() {
    let back = "Made in England\nZTT 12IS 1\n© 1983 ZTT Records";

    let found = criteria(&texts(&[back]), &[]);

    assert_eq!(found.catalogue_number.as_deref(), Some("ZTT 12IS 1"));
    assert_eq!(found.year.as_deref(), Some("1983"));
}

#[test]
fn a_barcode_with_a_wrong_check_digit_is_not_one() {
    let back = "5 012345 678901\nKR 012";

    let found = criteria(&texts(&[back]), &[]);

    assert_eq!(found.barcode, None);
    assert_eq!(found.catalogue_number.as_deref(), Some("KR 012"));
}

#[test]
fn speeds_sizes_label_codes_and_side_names_give_nothing() {
    let label = "SIDE 1\nSTEREO\n33 1/3 RPM\n12\" LP\nLC 0309\nMONO 2";

    let found = criteria(&texts(&[label]), &[]);

    assert_eq!(found, Criteria::default());
}
