//! A UI component that is used to scroll through a larger UI element.
//!
//! This is a thin wrapper around bevy's headless scroll widgets ([`ScrollArea`], [`Scrollbar`],
//! and [`ScrollbarThumb`]), which handle mouse wheel/trackpad scrolling, dragging the scrollbar's
//! thumb, and clicking the scrollbar's track.
//!
//! A [`ScrollBox`] is laid out as:
//! ```text
//! ScrollBox (your entity)
//! > Contents (overflow: scroll, ScrollArea) <- your children are moved here
//! > Scrollbar (Scrollbar)
//!   > Thumb (ScrollbarThumb)
//! ```

use bevy::{
    prelude::*,
    ui::UiSystems,
    ui_widgets::{ControlOrientation, ScrollArea, Scrollbar, ScrollbarThumb},
};

use crate::ui::UiSystemSet;

const SCROLLBAR_WIDTH: f32 = 10.0;
const MIN_THUMB_LENGTH: f32 = 24.0;

#[derive(Component, Default, Debug, Reflect)]
#[require(Node)]
/// Put content you want to scroll through as a child of this.
///
/// This should have a constrained height (for example, a fixed height or `flex_grow` with
/// `min_height: Val::Px(0.0)`), otherwise it will just grow to fit its contents.
pub struct ScrollBox {
    /// How far the contents are scrolled. Change this to scroll the contents.
    ///
    /// - `Val::Px` scrolls to that position once.
    /// - `Val::Percent` keeps the contents scrolled to that point, even as they change size. For
    ///   example, `Val::Percent(100.0)` stays at the bottom as content is added. This holds until
    ///   the user scrolls.
    ///
    /// When the user scrolls, this is set to the new scroll position (in `Val::Px`).
    pub scroll_amount: Val,
    /// The styles of this scroll box
    pub styles: ScrollerStyles,
    /// If this is true, no scrollbar will be created for this. It can only be scrolled via mouse
    /// wheel
    pub no_scrollbar: bool,
}

#[derive(Debug, Reflect)]
/// Styles to further customize the scrollbox
pub struct ScrollerStyles {
    /// The color of the scrollbar's thumb (the part you drag)
    pub scrollbar_color: Color,
    /// The color of the scrollbar's track (behind the thumb)
    pub scrollbar_background_color: Color,
}

impl Default for ScrollerStyles {
    fn default() -> Self {
        Self {
            scrollbar_color: Color::srgba(1.0, 1.0, 1.0, 0.4),
            scrollbar_background_color: Color::srgba(0.0, 0.0, 0.0, 0.25),
        }
    }
}

#[derive(Component, Debug)]
/// The entities that make up a [`ScrollBox`]. Placed on the [`ScrollBox`] entity.
struct ScrollBoxParts {
    contents: Entity,
    scrollbar: Option<Entity>,
}

#[derive(Component, Debug)]
/// Placed on the contents of a [`ScrollBox`]
struct ScrollBoxContents {
    /// The [`ScrollBox`] entity
    scroll_box: Entity,
    /// The last scroll position set from [`ScrollBox::scroll_amount`]. Any other position must
    /// have come from the user scrolling.
    applied_scroll: Option<f32>,
}

fn on_add_scroll_box(mut commands: Commands, mut q_added: Query<(Entity, &ScrollBox, &mut Node), Added<ScrollBox>>) {
    for (ent, scroll_box, mut node) in q_added.iter_mut() {
        node.flex_direction = FlexDirection::Row;
        node.align_items = AlignItems::Stretch;
        node.overflow = Overflow::hidden();

        let contents = commands
            .spawn((
                Name::new("ScrollBox Contents"),
                ScrollBoxContents {
                    scroll_box: ent,
                    applied_scroll: None,
                },
                ScrollArea,
                Node {
                    flex_grow: 1.0,
                    min_width: Val::Px(0.0),
                    min_height: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..Default::default()
                },
                ChildOf(ent),
            ))
            .id();

        let scrollbar = (!scroll_box.no_scrollbar).then(|| {
            commands
                .spawn((
                    Name::new("ScrollBox Scrollbar"),
                    Scrollbar::new(contents, ControlOrientation::Vertical, MIN_THUMB_LENGTH),
                    BackgroundColor(scroll_box.styles.scrollbar_background_color),
                    Node {
                        width: Val::Px(SCROLLBAR_WIDTH),
                        flex_shrink: 0.0,
                        margin: UiRect::left(Val::Px(4.0)),
                        border_radius: BorderRadius::all(Val::Px(SCROLLBAR_WIDTH / 2.0)),
                        ..Default::default()
                    },
                    ChildOf(ent),
                ))
                .with_children(|p| {
                    p.spawn((
                        Name::new("ScrollBox Scrollbar Thumb"),
                        ScrollbarThumb {
                            border_radius: BorderRadius::all(Val::Px(SCROLLBAR_WIDTH / 2.0)),
                            border: UiRect::ZERO,
                        },
                        BackgroundColor(scroll_box.styles.scrollbar_color),
                    ));
                })
                .id()
        });

        commands.entity(ent).insert(ScrollBoxParts { contents, scrollbar });
    }
}

/// Anything added as a direct child of the [`ScrollBox`] belongs in its contents.
///
/// This also handles the children that were there when the [`ScrollBox`] was created.
fn move_children_into_contents(mut commands: Commands, q_scroll_box: Query<(&ScrollBoxParts, &Children), Changed<Children>>) {
    for (parts, children) in q_scroll_box.iter() {
        for child in children.iter() {
            if child != parts.contents && Some(child) != parts.scrollbar {
                commands.entity(child).insert(ChildOf(parts.contents));
            }
        }
    }
}

/// The maximum distance (in logical pixels) the contents can be scrolled
fn max_scroll(contents: &ComputedNode) -> f32 {
    ((contents.content_size().y - contents.size().y) * contents.inverse_scale_factor()).max(0.0)
}

/// When the user scrolls (mouse wheel, dragging the scrollbar, etc), this sets
/// [`ScrollBox::scroll_amount`] to where they scrolled to.
///
/// This runs before [`apply_scroll_amount`] so a `Val::Percent` doesn't overwrite their scrolling.
fn detect_user_scrolling(q_contents: Query<(Ref<ScrollPosition>, &ScrollBoxContents)>, mut q_scroll_box: Query<&mut ScrollBox>) {
    for (scroll_pos, contents) in q_contents.iter() {
        if !scroll_pos.is_changed() || scroll_pos.is_added() {
            continue;
        }

        if contents.applied_scroll.is_some_and(|applied| (applied - scroll_pos.y).abs() < 0.5) {
            // This was us applying the scroll amount, not the user
            continue;
        }

        let Ok(mut scroll_box) = q_scroll_box.get_mut(contents.scroll_box) else {
            continue;
        };

        // This is not a request to scroll, so don't trigger change detection.
        scroll_box.bypass_change_detection().scroll_amount = Val::Px(scroll_pos.y);
    }
}

/// Applies [`ScrollBox::scroll_amount`] to the scroll position.
///
/// Runs after layout so that any contents added this frame are accounted for. `Val::Percent`
/// amounts are applied every frame, since the size of the contents may change (for example, text
/// that was just made visible may not be fully measured until the next frame).
fn apply_scroll_amount(
    q_scroll_box: Query<(Ref<ScrollBox>, Ref<ScrollBoxParts>)>,
    mut q_contents: Query<(&mut ScrollPosition, &mut ScrollBoxContents, &ComputedNode)>,
) {
    for (scroll_box, parts) in q_scroll_box.iter() {
        let follow = matches!(scroll_box.scroll_amount, Val::Percent(_));
        if !follow && !scroll_box.is_changed() && !parts.is_added() {
            continue;
        }

        let Ok((mut scroll_pos, mut contents, contents_node)) = q_contents.get_mut(parts.contents) else {
            continue;
        };

        let max = max_scroll(contents_node);
        let target = match scroll_box.scroll_amount {
            Val::Px(px) => px,
            Val::Percent(percent) => max * percent / 100.0,
            _ => 0.0,
        }
        .clamp(0.0, max);

        if contents.applied_scroll != Some(target) {
            contents.applied_scroll = Some(target);
        }
        if scroll_pos.y != target {
            scroll_pos.y = target;
        }
    }
}

/// Only show the scrollbar when there's something to scroll.
///
/// This uses [`Visibility`] rather than [`Display`] so the contents don't change width (and
/// potentially height) when the scrollbar appears.
fn hide_unneeded_scrollbars(
    q_scroll_box: Query<&ScrollBoxParts>,
    q_contents: Query<&ComputedNode>,
    mut q_visibility: Query<&mut Visibility>,
) {
    for parts in q_scroll_box.iter() {
        let Some(scrollbar) = parts.scrollbar else {
            continue;
        };

        let Ok(contents_node) = q_contents.get(parts.contents) else {
            continue;
        };

        let Ok(mut visibility) = q_visibility.get_mut(scrollbar) else {
            continue;
        };

        let new_visibility = if max_scroll(contents_node) > 0.0 {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };

        visibility.set_if_neq(new_visibility);
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(
        Update,
        (on_add_scroll_box, move_children_into_contents).chain().in_set(UiSystemSet::DoUi),
    )
    .add_systems(
        PostUpdate,
        (detect_user_scrolling, apply_scroll_amount, hide_unneeded_scrollbars)
            .chain()
            .after(UiSystems::Layout),
    )
    .register_type::<ScrollBox>();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        register(&mut app);
        app
    }

    fn children(app: &App, ent: Entity) -> Vec<Entity> {
        app.world().get::<Children>(ent).map(|c| c.to_vec()).unwrap_or_default()
    }

    #[test]
    fn children_are_moved_into_scrollable_contents() {
        let mut app = setup();
        let root = app.world_mut().spawn(ScrollBox::default()).id();
        let first = app.world_mut().spawn(ChildOf(root)).id();
        let second = app.world_mut().spawn(ChildOf(root)).id();

        app.update();

        let parts = app.world().get::<ScrollBoxParts>(root).unwrap();
        let (contents, scrollbar) = (parts.contents, parts.scrollbar.expect("Should have a scrollbar"));

        assert_eq!(children(&app, root), vec![contents, scrollbar]);
        assert_eq!(children(&app, contents), vec![first, second]);
        assert!(app.world().get::<ScrollArea>(contents).is_some());
        assert_eq!(app.world().get::<Scrollbar>(scrollbar).unwrap().target, contents);
        assert_eq!(children(&app, scrollbar).len(), 1);
        assert!(app.world().get::<ScrollbarThumb>(children(&app, scrollbar)[0]).is_some());

        // Children added later also end up in the contents, after the existing ones
        let third = app.world_mut().spawn(ChildOf(root)).id();
        app.update();

        assert_eq!(children(&app, root), vec![contents, scrollbar]);
        assert_eq!(children(&app, contents), vec![first, second, third]);
    }

    #[test]
    fn no_scrollbar_still_scrolls() {
        let mut app = setup();
        let root = app
            .world_mut()
            .spawn(ScrollBox {
                no_scrollbar: true,
                ..Default::default()
            })
            .id();

        app.update();

        let parts = app.world().get::<ScrollBoxParts>(root).unwrap();
        assert!(parts.scrollbar.is_none());
        assert_eq!(children(&app, root), vec![parts.contents]);
        assert!(app.world().get::<ScrollArea>(parts.contents).is_some());
    }

    fn set_sizes(app: &mut App, contents: Entity, visible: f32, content: f32) {
        let mut node = app.world_mut().get_mut::<ComputedNode>(contents).unwrap();
        node.size = Vec2::new(50.0, visible);
        node.content_size = Vec2::new(50.0, content);
        node.inverse_scale_factor = 1.0;
    }

    #[test]
    fn scroll_amount_is_applied_clamped_and_synced_back() {
        let mut app = setup();
        let root = app.world_mut().spawn(ScrollBox::default()).id();
        app.update();

        let contents = app.world().get::<ScrollBoxParts>(root).unwrap().contents;
        let scroll_y = |app: &App| app.world().get::<ScrollPosition>(contents).unwrap().y;
        let amount = |app: &App| app.world().get::<ScrollBox>(root).unwrap().scroll_amount;

        // Pretend layout measured 500px of contents in a 100px tall box
        set_sizes(&mut app, contents, 100.0, 500.0);

        app.world_mut().get_mut::<ScrollBox>(root).unwrap().scroll_amount = Val::Px(10_000.0);
        app.update();
        assert_eq!(scroll_y(&app), 400.0);

        app.world_mut().get_mut::<ScrollBox>(root).unwrap().scroll_amount = Val::Px(25.0);
        app.update();
        assert_eq!(scroll_y(&app), 25.0);
        assert_eq!(amount(&app), Val::Px(25.0));

        // The user scrolling (eg via mouse wheel) updates scroll_amount
        app.world_mut().get_mut::<ScrollPosition>(contents).unwrap().y = 123.0;
        app.update();
        assert_eq!(amount(&app), Val::Px(123.0));
        assert_eq!(scroll_y(&app), 123.0);
    }

    #[test]
    fn percent_scroll_amount_follows_contents_until_user_scrolls() {
        let mut app = setup();
        let root = app.world_mut().spawn(ScrollBox::default()).id();
        app.update();

        let contents = app.world().get::<ScrollBoxParts>(root).unwrap().contents;
        let scroll_y = |app: &App| app.world().get::<ScrollPosition>(contents).unwrap().y;

        // Like the chat being opened: asked to show the bottom before its contents are measured
        set_sizes(&mut app, contents, 0.0, 0.0);
        app.world_mut().get_mut::<ScrollBox>(root).unwrap().scroll_amount = Val::Percent(100.0);
        app.update();
        assert_eq!(scroll_y(&app), 0.0);

        // Measured on a later frame
        set_sizes(&mut app, contents, 100.0, 500.0);
        app.update();
        assert_eq!(scroll_y(&app), 400.0);

        // New content keeps it pinned to the bottom
        set_sizes(&mut app, contents, 100.0, 700.0);
        app.update();
        assert_eq!(scroll_y(&app), 600.0);
        assert_eq!(app.world().get::<ScrollBox>(root).unwrap().scroll_amount, Val::Percent(100.0));

        // Once the user scrolls up, new content no longer moves them
        app.world_mut().get_mut::<ScrollPosition>(contents).unwrap().y = 200.0;
        app.update();
        assert_eq!(app.world().get::<ScrollBox>(root).unwrap().scroll_amount, Val::Px(200.0));

        set_sizes(&mut app, contents, 100.0, 900.0);
        app.update();
        assert_eq!(scroll_y(&app), 200.0);
    }
}
