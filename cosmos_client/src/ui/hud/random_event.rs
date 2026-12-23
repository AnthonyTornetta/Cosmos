//! Shows a banner at the top of the HUD when a random event starts, colored by its category.

use bevy::prelude::*;
use cosmos_core::{
    ecs::NeedsDespawned,
    state::GameState,
    universe::random_events::{RandomEventCategory, RandomEventStartedMessage},
};

use crate::ui::font::DefaultFont;

/// How long it takes for a banner to fade in
const FADE_IN_SECS: f32 = 0.4;
/// How long a banner is fully visible for
const SHOW_SECS: f32 = 8.0;
/// How long it takes for a banner to fade out
const FADE_OUT_SECS: f32 = 1.5;

/// Older banners are removed if more than this many are shown at once
const MAX_BANNERS: usize = 3;

const BANNER_WIDTH: f32 = 560.0;
const BACKGROUND: Color = Color::srgba(0.04, 0.05, 0.07, 0.85);
const DESCRIPTION_COLOR: Color = Color::srgb(0.9, 0.9, 0.9);

/// The color that represents each category of event
fn category_color(category: RandomEventCategory) -> Color {
    match category {
        RandomEventCategory::Hostile => Color::srgb(1.0, 0.32, 0.28),
        RandomEventCategory::Positive => Color::srgb(0.35, 0.9, 0.45),
        RandomEventCategory::Neutral => Color::srgb(1.0, 0.8, 0.3),
    }
}

#[derive(Component)]
/// Holds every random event banner, newest at the bottom
struct RandomEventBannerList;

#[derive(Component)]
/// A banner announcing a random event. Stores how long it has been shown for (in seconds).
struct RandomEventBanner(f32);

#[derive(Component)]
/// A colored part of a banner that fades in and out with it
struct BannerPart {
    banner: Entity,
    color: Color,
}

#[derive(Component)]
/// The banner's border color, which fades in and out with it
struct BannerBorder(Color);

fn create_banner_list(mut commands: Commands) {
    commands.spawn((
        Name::new("Random Event Banners"),
        RandomEventBannerList,
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(10.0),
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(12.0),
            ..Default::default()
        },
    ));
}

fn show_banners(
    mut commands: Commands,
    mut mr_started: MessageReader<RandomEventStartedMessage>,
    q_list: Query<Entity, With<RandomEventBannerList>>,
    q_banners: Query<(Entity, &RandomEventBanner)>,
    font: Res<DefaultFont>,
) {
    let Ok(list) = q_list.single() else {
        return;
    };

    // (banner, age), oldest first
    let mut shown = q_banners.iter().map(|(e, b)| (e, b.0)).collect::<Vec<_>>();
    shown.sort_by(|a, b| b.1.total_cmp(&a.1));

    for ev in mr_started.read() {
        // Make room by removing the oldest banners
        while shown.len() >= MAX_BANNERS {
            let (oldest, _) = shown.remove(0);
            commands.entity(oldest).insert(NeedsDespawned);
        }

        let color = category_color(ev.category);
        let text_font = |size: f32| TextFont {
            font: font.get().into(),
            font_size: FontSize::Px(size),
            ..Default::default()
        };

        let banner = commands
            .spawn((
                Name::new(format!("Random Event Banner - {}", ev.title)),
                RandomEventBanner(0.0),
                Node {
                    width: Val::Px(BANNER_WIDTH),
                    border: UiRect::all(Val::Px(2.0)),
                    ..Default::default()
                },
                BackgroundColor(Color::NONE),
                BorderColor::all(Color::NONE),
                ChildOf(list),
            ))
            .id();

        commands
            .entity(banner)
            .insert((BannerPart { banner, color: BACKGROUND }, BannerBorder(color.with_alpha(0.6))));

        // Thick bar down the left side in the category's color
        commands.spawn((
            Name::new("Category Bar"),
            Node {
                width: Val::Px(10.0),
                ..Default::default()
            },
            BackgroundColor(Color::NONE),
            BannerPart { banner, color },
            ChildOf(banner),
        ));

        let content = commands
            .spawn((
                Name::new("Content"),
                Node {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    padding: UiRect::axes(Val::Px(18.0), Val::Px(12.0)),
                    row_gap: Val::Px(4.0),
                    ..Default::default()
                },
                ChildOf(banner),
            ))
            .id();

        for (text, size, color) in [(ev.title.clone(), 28.0, color), (ev.description.clone(), 18.0, DESCRIPTION_COLOR)] {
            commands.spawn((
                Text::new(text),
                text_font(size),
                TextColor(Color::NONE),
                BannerPart { banner, color },
                ChildOf(content),
            ));
        }

        shown.push((banner, 0.0));
    }
}

/// How visible a banner is (0 to 1) after being shown for this long, or [`None`] once it's done
fn banner_alpha(age: f32) -> Option<f32> {
    if age < FADE_IN_SECS {
        Some(age / FADE_IN_SECS)
    } else if age < FADE_IN_SECS + SHOW_SECS {
        Some(1.0)
    } else if age < FADE_IN_SECS + SHOW_SECS + FADE_OUT_SECS {
        Some(1.0 - (age - FADE_IN_SECS - SHOW_SECS) / FADE_OUT_SECS)
    } else {
        None
    }
}

fn tick_banners(mut commands: Commands, mut q_banners: Query<(Entity, &mut RandomEventBanner)>, time: Res<Time>) {
    for (entity, mut banner) in q_banners.iter_mut() {
        banner.0 += time.delta_secs();

        if banner_alpha(banner.0).is_none() {
            commands.entity(entity).insert(NeedsDespawned);
        }
    }
}

fn fade_banners(
    q_banners: Query<&RandomEventBanner>,
    mut q_parts: Query<(
        &BannerPart,
        Option<&BannerBorder>,
        Option<&mut BackgroundColor>,
        Option<&mut BorderColor>,
        Option<&mut TextColor>,
    )>,
) {
    let fade = |color: Color, alpha: f32| color.with_alpha(color.alpha() * alpha);

    for (part, border_color, background, border, text) in q_parts.iter_mut() {
        let Ok(banner) = q_banners.get(part.banner) else {
            continue;
        };

        let alpha = banner_alpha(banner.0).unwrap_or(0.0);

        if let Some(mut text) = text {
            text.0 = fade(part.color, alpha);
        } else if let Some(mut background) = background {
            background.0 = fade(part.color, alpha);
        }

        if let (Some(mut border), Some(border_color)) = (border, border_color) {
            *border = BorderColor::all(fade(border_color.0, alpha));
        }
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(OnEnter(GameState::Playing), create_banner_list).add_systems(
        Update,
        (show_banners, tick_banners, fade_banners)
            .chain()
            .run_if(in_state(GameState::Playing)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_fades_in_then_out() {
        assert_eq!(banner_alpha(0.0), Some(0.0));
        assert_eq!(banner_alpha(FADE_IN_SECS + 1.0), Some(1.0));
        let fading = banner_alpha(FADE_IN_SECS + SHOW_SECS + FADE_OUT_SECS / 2.0).unwrap();
        assert!(fading > 0.0 && fading < 1.0);
        assert_eq!(banner_alpha(FADE_IN_SECS + SHOW_SECS + FADE_OUT_SECS + 0.1), None);
    }
}
