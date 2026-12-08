use eframe::egui::{self, *};

pub const BG: Color32 = Color32::from_rgb(19, 20, 24);
pub const SIDEBAR: Color32 = Color32::from_rgb(24, 25, 30);
pub const SURFACE: Color32 = Color32::from_rgb(29, 30, 36);
pub const BORDER: Color32 = Color32::from_rgb(49, 51, 60);
pub const TEXT: Color32 = Color32::from_rgb(234, 235, 239);
pub const MUTED: Color32 = Color32::from_rgb(179, 183, 197);
pub const PINK: Color32 = Color32::from_rgb(247, 0, 113);
pub const GREEN: Color32 = Color32::from_rgb(126, 213, 170);
pub const AMBER: Color32 = Color32::from_rgb(245, 188, 118);
pub const ERROR: Color32 = Color32::from_rgb(255, 139, 151);

pub fn install(ctx: &Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = vec2(9.0, 8.0);
    style.spacing.button_padding = vec2(12.0, 7.0);
    style.spacing.interact_size.y = 31.0;
    style.spacing.scroll = egui::style::ScrollStyle::solid();
    for (role, size) in [
        (TextStyle::Small, 12.0),
        (TextStyle::Body, 14.0),
        (TextStyle::Button, 13.0),
        (TextStyle::Heading, 26.0),
    ] {
        style.text_styles.insert(role, FontId::proportional(size));
    }
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::monospace(12.0));
    let v = &mut style.visuals;
    v.panel_fill = BG;
    v.window_fill = SURFACE;
    v.extreme_bg_color = BG;
    v.faint_bg_color = SURFACE;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = Color32::from_rgb(95, 29, 61);
    v.selection.stroke = Stroke::new(1.0_f32, PINK);
    v.hyperlink_color = Color32::from_rgb(255, 119, 170);
    v.warn_fg_color = AMBER;
    v.error_fg_color = ERROR;
    v.window_corner_radius = CornerRadius::same(7);
    v.menu_corner_radius = CornerRadius::same(5);
    for (state, fill, border) in [
        (&mut v.widgets.noninteractive, SURFACE, BORDER),
        (
            &mut v.widgets.inactive,
            Color32::from_rgb(36, 38, 45),
            BORDER,
        ),
        (&mut v.widgets.hovered, Color32::from_rgb(45, 47, 57), MUTED),
        (&mut v.widgets.active, Color32::from_rgb(61, 43, 58), PINK),
        (&mut v.widgets.open, SURFACE, MUTED),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0_f32, border);
        state.fg_stroke = Stroke::new(1.0_f32, TEXT);
        state.corner_radius = CornerRadius::same(5);
        state.expansion = 0.0;
    }
    ctx.set_style(style);

    let fonts = [
        ("segoe", "segoeui.ttf", FontFamily::Proportional),
        ("consolas", "consola.ttf", FontFamily::Monospace),
    ];
    let system = std::env::var_os("SystemRoot").map(std::path::PathBuf::from);
    let mut def = FontDefinitions::default();
    for (name, filename, family) in fonts {
        if let Some(bytes) = system
            .as_ref()
            .and_then(|root| std::fs::read(root.join("Fonts").join(filename)).ok())
        {
            def.font_data
                .insert(name.into(), FontData::from_owned(bytes).into());
            def.families
                .entry(family)
                .or_default()
                .insert(0, name.into());
        }
    }
    ctx.set_fonts(def);
}

pub fn wordmark() -> anyhow::Result<ColorImage> {
    let source = include_bytes!("../../../docs/branding/banner.png");
    let mut decoder = png::Decoder::new(std::io::Cursor::new(source));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info()?;
    let mut bytes = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or_else(|| anyhow::anyhow!("branding image is too large"))?
    ];
    let frame = reader.next_frame(&mut bytes)?;
    let (width, height) = (frame.width as usize, frame.height as usize);
    anyhow::ensure!(
        (width, height, frame.color_type) == (1280, 640, png::ColorType::Rgba),
        "unexpected branding image layout"
    );
    // Isolate the original white and pink artwork from the banner's dark
    // background. The crop excludes the tagline beneath the wordmark.
    let (x0, x1, y0, y1) = (269, 1009, 234, 383);
    let mut image = ColorImage::filled([x1 - x0, y1 - y0], Color32::TRANSPARENT);
    for y in y0..y1 {
        for x in x0..x1 {
            let at = (y * width + x) * 4;
            let [r, g, b, _] = bytes[at..at + 4].try_into().unwrap();
            let color = if g > 110 && r.abs_diff(g) < 44 && b.abs_diff(g) < 44 {
                Color32::from_white_alpha(g)
            } else if (503..687).contains(&x) && r > 112 && g < 75 && b < 155 {
                Color32::from_rgba_unmultiplied(PINK.r(), PINK.g(), PINK.b(), r.saturating_add(8))
            } else {
                Color32::TRANSPARENT
            };
            image[(x - x0, y - y0)] = color;
        }
    }
    Ok(image)
}

pub fn window_icon(mark: &ColorImage) -> egui::IconData {
    let mut rgba = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32 {
        for x in 0..32 {
            let color = if (2..30).contains(&x) && (5..27).contains(&y) {
                mark[(234 + (x - 2) * 184 / 28, (y - 5) * 149 / 22)]
            } else {
                Color32::TRANSPARENT
            };
            rgba.extend_from_slice(&color.to_srgba_unmultiplied());
        }
    }
    egui::IconData {
        rgba,
        width: 32,
        height: 32,
    }
}

pub fn logo(ui: &mut Ui, logo: &TextureHandle, width: f32) {
    ui.add(
        Image::new(logo)
            .fit_to_exact_size(vec2(width, width * 149.0 / 740.0))
            .alt_text("deVIant"),
    );
}

pub fn card(ui: &mut Ui, children: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(6)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            children(ui);
        });
}

pub fn caption(ui: &mut Ui, value: impl Into<WidgetText>) {
    ui.label(value.into().color(MUTED).small());
}

pub fn key_value(ui: &mut Ui, key: &str, value: impl Into<WidgetText>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        caption(ui, key);
        ui.label(value);
    });
}

#[derive(Clone, Copy)]
pub enum Icon {
    Home,
    Chip,
    Cache,
    Log,
    Settings,
}

pub fn nav(ui: &mut Ui, text: &str, icon: Icon, active: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 37.0), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), active, text)
    });
    let p = ui.painter();
    if active || response.hovered() || response.has_focus() {
        p.rect_filled(
            rect,
            5,
            if active {
                Color32::from_rgb(50, 29, 43)
            } else {
                SURFACE
            },
        );
    }
    if active {
        p.rect_filled(
            Rect::from_min_size(rect.left_top() + vec2(0.0, 8.0), vec2(2.0, 21.0)),
            1,
            PINK,
        );
    }
    let color = if active {
        Color32::from_rgb(255, 130, 178)
    } else if response.hovered() {
        TEXT
    } else {
        MUTED
    };
    let origin = rect.left_center() + vec2(12.0, -8.0);
    let pt = |x, y| origin + vec2(x, y);
    let stroke = Stroke::new(1.35_f32, color);
    let path = |coords: &[(f32, f32)]| {
        p.add(Shape::line(
            coords.iter().map(|&(x, y)| pt(x, y)).collect(),
            stroke,
        ));
    };
    match icon {
        Icon::Home => path(&[
            (1., 7.),
            (8., 1.),
            (15., 7.),
            (14., 7.),
            (14., 15.),
            (10., 15.),
            (10., 10.),
            (6., 10.),
            (6., 15.),
            (2., 15.),
            (2., 7.),
        ]),
        Icon::Chip => {
            path(&[(4., 4.), (12., 4.), (12., 12.), (4., 12.), (4., 4.)]);
            for offset in [5., 8., 11.] {
                path(&[(offset, 1.), (offset, 4.)]);
                path(&[(offset, 12.), (offset, 15.)]);
                path(&[(1., offset), (4., offset)]);
                path(&[(12., offset), (15., offset)]);
            }
        }
        Icon::Cache => {
            path(&[
                (1., 6.),
                (3., 2.),
                (13., 2.),
                (15., 6.),
                (15., 14.),
                (1., 14.),
                (1., 6.),
                (15., 6.),
            ]);
            path(&[(4., 10.), (6., 10.)]);
        }
        Icon::Log => {
            path(&[
                (3., 1.),
                (10., 1.),
                (14., 5.),
                (14., 15.),
                (3., 15.),
                (3., 1.),
            ]);
            path(&[(6., 7.), (11., 7.)]);
            path(&[(6., 11.), (11., 11.)]);
        }
        Icon::Settings => {
            path(&[
                (6., 1.),
                (10., 1.),
                (11., 3.),
                (14., 4.),
                (15., 8.),
                (13., 10.),
                (13., 13.),
                (9., 15.),
                (6., 14.),
                (3., 14.),
                (1., 10.),
                (2., 7.),
                (2., 4.),
                (5., 3.),
                (6., 1.),
            ]);
            p.circle_stroke(pt(8., 8.), 2.4, stroke);
        }
    }
    p.text(
        rect.left_center() + vec2(37., 0.),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(14.),
        color,
    );
    response
}
