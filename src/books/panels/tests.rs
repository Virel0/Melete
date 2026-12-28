use super::*;
use image::Luma;

/// A page of `shade` with each of `panels` (left, top, right, bottom) drawn on it: a border, and
/// art inside in stripes, with some of the page's own shade.
fn page((width, height): (u32, u32), shade: u8, panels: &[(u32, u32, u32, u32)]) -> GrayImage {
    let mut page = GrayImage::from_pixel(width, height, Luma([shade]));
    for &(left, top, right, bottom) in panels {
        for y in top..bottom {
            for x in left..right {
                let border = x < left + 3 || x >= right - 3 || y < top + 3 || y >= bottom - 3;
                let art = [255, 120, 0, 190][((x / 9 + y / 7) % 4) as usize];
                page.put_pixel(x, y, Luma([if border { 255 - shade } else { art }]));
            }
        }
    }
    page
}

fn found(page: &GrayImage, reading: Reading) -> Vec<(u32, u32, u32, u32)> {
    panels(page, reading)
        .into_iter()
        .map(|p| (p.x, p.y, p.x + p.width, p.y + p.height))
        .collect()
}

const TOP: (u32, u32, u32, u32) = (40, 40, 760, 380);
const LEFT: (u32, u32, u32, u32) = (40, 400, 390, 1160);
const UPPER_RIGHT: (u32, u32, u32, u32) = (410, 400, 760, 780);
const LOWER_RIGHT: (u32, u32, u32, u32) = (410, 800, 760, 1160);

#[test]
fn panels_are_read_down_the_page_and_the_way_it_reads_across() {
    for shade in [255, 0, 240] {
        let page = page((800, 1200), shade, &[TOP, LEFT, UPPER_RIGHT, LOWER_RIGHT]);
        assert_eq!(
            found(&page, Reading::LeftToRight),
            [TOP, LEFT, UPPER_RIGHT, LOWER_RIGHT]
        );
        assert_eq!(
            found(&page, Reading::RightToLeft),
            [TOP, UPPER_RIGHT, LOWER_RIGHT, LEFT]
        );
    }
}

#[test]
fn a_narrow_gutter_counts_between_two_borders() {
    let (one, two) = ((40, 40, 398, 1160), (401, 40, 760, 1160));
    let bordered = page((800, 1200), 255, &[one, two]);
    assert_eq!(found(&bordered, Reading::LeftToRight), [one, two]);
    // As narrow a band with no border beside it is only light art.
    let mut art = page((800, 1200), 255, &[(40, 40, 760, 1160)]);
    for y in 0..1200 {
        for x in 385..415 {
            let light = (399..402).contains(&x) || y % 2 == 0;
            art.put_pixel(x, y, Luma([if light { 255 } else { 0 }]));
        }
    }
    assert_eq!(found(&art, Reading::LeftToRight), []);
}

#[test]
fn a_page_cropped_to_its_borders_is_still_cut() {
    let (one, two) = ((0, 0, 800, 590), (0, 610, 800, 1200));
    let page = page((800, 1200), 255, &[one, two]);
    assert_eq!(found(&page, Reading::LeftToRight), [one, two]);
}

#[test]
fn pages_without_clear_gutters_are_read_whole() {
    let blank = page((800, 1200), 255, &[]);
    let splash = page((800, 1200), 255, &[(0, 0, 800, 1200)]);
    let one = page((800, 1200), 255, &[(40, 40, 760, 1160)]);
    // Art running over the gutter.
    let mut crossed = page(
        (800, 1200),
        255,
        &[(40, 40, 760, 590), (40, 610, 760, 1160)],
    );
    for y in 500..700 {
        for x in 200..500 {
            crossed.put_pixel(x, y, Luma([90]));
        }
    }
    let grey = GrayImage::from_pixel(800, 1200, Luma([128]));
    let tiny = page((40, 40), 255, &[]);
    for page in [blank, splash, one, crossed, grey, tiny] {
        assert_eq!(found(&page, Reading::RightToLeft), []);
    }
}

#[test]
fn facing_pages_are_read_one_after_the_other() {
    let (a, b) = ((40, 40, 760, 590), (40, 610, 760, 1160));
    let (c, d) = ((840, 40, 1560, 400), (840, 420, 1560, 1160));
    let spread = page((1600, 1200), 255, &[a, b, c, d]);
    assert_eq!(found(&spread, Reading::LeftToRight), [a, b, c, d]);
    assert_eq!(found(&spread, Reading::RightToLeft), [c, d, a, b]);
}

#[test]
fn words_between_panels_go_with_the_nearest_and_page_numbers_are_left_out() {
    let mut page = page(
        (800, 1200),
        255,
        &[(40, 40, 760, 560), (40, 640, 760, 1120)],
    );
    let mut ink = |left: u32, top: u32, right: u32, bottom: u32| {
        for y in top..bottom {
            for x in left..right {
                page.put_pixel(x, y, Luma([0]));
            }
        }
    };
    ink(100, 575, 300, 590);
    ink(395, 1165, 410, 1180);
    assert_eq!(
        found(&page, Reading::LeftToRight),
        [(40, 40, 760, 590), (40, 640, 760, 1120)]
    );
}

#[test]
fn a_panel_keeps_its_place_at_another_size() {
    let panel = Panel {
        x: 100,
        y: 50,
        width: 700,
        height: 1150,
    };
    assert_eq!(
        panel.scaled((800, 1200), (1601, 2400)),
        Panel {
            x: 200,
            y: 100,
            width: 1401,
            height: 2300
        }
    );
}
