//! Renders items as 3d models at based off the RenderItem present in a UI element

use bevy::picking::hover::PickingInteraction;
use bevy::{prelude::*, window::PrimaryWindow};
use cosmos_core::{
    ecs::NeedsDespawned,
    item::{Item, usable::cooldown::ItemCooldown},
    registry::{Registry, identifiable::Identifiable},
    state::GameState,
};
use photo_booth::RenderedItemAtlas;

use crate::lang::Lang;

use super::{
    UiSystemSet,
    constants::{PANEL_ACCENT, PANEL_BACKGROUND, PANEL_TEXT},
    font::DefaultFont,
};

pub mod photo_booth;

#[derive(Debug, Component, Reflect)]
/// Put this onto a UI element to render a 3D item there
pub struct RenderItem {
    /// The item's id
    pub item_id: u16,
}

#[derive(Debug, Component, Reflect, Default)]
/// Indicates that this [`RenderItem`] should have a cooldown amount rendered
pub struct RenderItemCooldown(pub ItemCooldown);

impl RenderItemCooldown {
    /// Indicates that this [`RenderItem`] should have a cooldown amount rendered
    pub fn new(cooldown: ItemCooldown) -> Self {
        Self(cooldown)
    }

    /// Returns this as a percent between 0.0 and 100.0 (0.0 meaning no cooldown)
    pub fn as_percent(&self) -> f32 {
        self.0.get() * 100.0
    }
}

#[derive(Component)]
struct ItemTooltipPointer(Entity);

#[derive(Component)]
/// Put this component on any [`RenderItem`] that you don't want to have a tooltip on hover.
pub struct NoHoverTooltip;

#[derive(Component)]
/// The hover tooltip for an item.
///
/// This is spawned as its own UI root (not as a child of the item it describes) so that it is
/// never clipped by the item's containers and is always drawn above every other UI element.
struct ItemTooltip {
    /// The UI node this tooltip describes
    owner: Entity,
}

/// Tooltips should always be drawn above everything else
const TOOLTIP_Z_INDEX: i32 = i32::MAX;

#[derive(Component, Reflect, Debug)]
/// A [`RenderItem`] with this will display this text instead of the item's name.
pub struct CustomHoverTooltip(String);

impl CustomHoverTooltip {
    /// Creates a new Hover Tooltip with this text
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }
}

fn render_tooltips(
    mut commands: Commands,
    q_changed_interaction: Query<
        (Entity, &PickingInteraction, &RenderItem, Option<&ItemTooltipPointer>),
        (Without<NoHoverTooltip>, Changed<PickingInteraction>, Without<CustomHoverTooltip>),
    >,
    q_changed_interaction_custom: Query<
        (Entity, &PickingInteraction, &CustomHoverTooltip, Option<&ItemTooltipPointer>),
        (Without<NoHoverTooltip>, Changed<PickingInteraction>),
    >,
    q_any_item_tooltips: Query<&PickingInteraction, With<ItemTooltipPointer>>,
    q_target_camera: Query<&ComputedUiTargetCamera>,
    font: Res<DefaultFont>,
    items: Res<Registry<Item>>,
    lang: Res<Lang<Item>>,
) {
    let mut spawned = false;
    for (ent, interaction, text, hovered_tooltip) in q_changed_interaction
        .iter()
        .map(|(ent, interaction, render_item, hovered_tooltip)| {
            let unlocalized_name = items.from_numeric_id(render_item.item_id).unlocalized_name();
            let item_name = lang.get_name_from_id(unlocalized_name).unwrap_or(unlocalized_name).to_owned();

            (ent, interaction, item_name, hovered_tooltip)
        })
        .chain(
            q_changed_interaction_custom
                .iter()
                .map(|(ent, interaction, custom, hovered_tooltip)| (ent, interaction, custom.0.clone(), hovered_tooltip)),
        )
    {
        if *interaction == PickingInteraction::None {
            if let Some(ht) = hovered_tooltip {
                commands.entity(ht.0).insert(NeedsDespawned);
                commands.entity(ent).remove::<ItemTooltipPointer>();
            }
        } else {
            if spawned {
                continue;
            };

            if hovered_tooltip.is_some() {
                continue;
            }

            if q_any_item_tooltips.iter().any(|x| *x != PickingInteraction::None) {
                // We only want one at a time
                continue;
            }

            spawned = true;

            let text_style = TextFont {
                font: font.0.clone().into(),
                font_size: FontSize::Px(20.0),
                ..Default::default()
            };

            let mut tt_ecmds = commands.spawn((
                ItemTooltip { owner: ent },
                Node {
                    position_type: PositionType::Absolute,
                    padding: UiRect::axes(Val::Px(14.0), Val::Px(10.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(10.0)),
                    ..Default::default()
                },
                BackgroundColor(PANEL_BACKGROUND.with_alpha(0.98)),
                BorderColor::all(PANEL_ACCENT),
                Pickable {
                    is_hoverable: false,
                    should_block_lower: false,
                },
                Name::new("Item Tooltip"),
                GlobalZIndex(TOOLTIP_Z_INDEX),
            ));

            // Since this isn't a child of the item, make sure it's rendered by the same camera
            if let Some(cam) = q_target_camera.get(ent).ok().and_then(|c| c.get()) {
                tt_ecmds.insert(UiTargetCamera(cam));
            }

            let tt_ent = tt_ecmds
                .with_children(|p| {
                    p.spawn((
                        Text::new(text),
                        Pickable {
                            is_hoverable: false,
                            should_block_lower: false,
                        },
                        text_style.clone(),
                        TextColor(PANEL_TEXT),
                    ));
                })
                .id();

            commands.entity(ent).insert(ItemTooltipPointer(tt_ent));
        }
    }
}

/// Tooltips aren't children of the item they describe, so they need to be cleaned up manually if
/// that item stops pointing to them (or is despawned).
fn despawn_orphaned_tooltips(
    mut commands: Commands,
    q_tooltip: Query<(Entity, &ItemTooltip), Without<NeedsDespawned>>,
    q_pointer: Query<&ItemTooltipPointer>,
) {
    for (tt_ent, tooltip) in q_tooltip.iter() {
        if q_pointer.get(tooltip.owner).is_ok_and(|p| p.0 == tt_ent) {
            continue;
        }

        commands.entity(tt_ent).insert(NeedsDespawned);
    }
}

fn reposition_tooltips(
    q_windows: Query<&Window, With<PrimaryWindow>>,
    mut q_tooltip: Query<(&mut Node, &mut Visibility, &ItemTooltip)>,
    q_owner_visibility: Query<&InheritedVisibility>,
) {
    let Ok(window) = q_windows.single() else {
        return;
    };

    let cursor_pos = window.cursor_position();

    for (mut tt_node, mut visibility, tooltip) in q_tooltip.iter_mut() {
        // This used to be inherited from the owner when the tooltip was its child
        let owner_visible = q_owner_visibility.get(tooltip.owner).is_ok_and(|v| v.get());

        let Some(cursor_pos) = cursor_pos.filter(|_| owner_visible) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };

        visibility.set_if_neq(Visibility::Inherited);

        tt_node.left = Val::Px(cursor_pos.x + 14.0);
        tt_node.top = Val::Px(cursor_pos.y + 14.0);
    }
}

#[derive(Component)]
struct RenderItemCooldownMarker;

fn render_cooldowns(
    mut commands: Commands,
    q_changed_render_items: Query<(Entity, &RenderItemCooldown, Option<&Children>), Changed<RenderItemCooldown>>,
    mut q_node: Query<&mut Node, With<RenderItemCooldownMarker>>,
    mut removed_render_item_cooldown: RemovedComponents<RenderItemCooldown>,
    q_children: Query<&Children>,
) {
    for removal in removed_render_item_cooldown.read() {
        if let Ok(children) = q_children.get(removal) {
            for child in children.iter() {
                if q_node.contains(child) {
                    commands.entity(child).insert(NeedsDespawned);
                }
            }
        }
    }

    'big_loop: for (changed_render_item_ent, cooldown, children) in q_changed_render_items.iter() {
        if let Some(children) = children {
            for child in children.iter() {
                if let Ok(mut node) = q_node.get_mut(child) {
                    node.height = Val::Percent(cooldown.as_percent());
                    continue 'big_loop;
                }
            }
        }

        // No suitable entity already exists - spawn one

        commands.entity(changed_render_item_ent).with_child((
            BackgroundColor(
                Srgba {
                    red: 1.0,
                    blue: 1.0,
                    green: 1.0,
                    alpha: 0.3,
                }
                .into(),
            ),
            RenderItemCooldownMarker,
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(cooldown.as_percent()),
                ..Default::default()
            },
        ));
    }
}

fn render_items(
    mut commands: Commands,
    items: Res<Registry<Item>>,
    q_changed_render_items: Query<(Entity, &RenderItem), Changed<RenderItem>>,
    item_atlas: Res<RenderedItemAtlas>,
    mut removed_render_items: RemovedComponents<RenderItem>,
) {
    for entity in removed_render_items.read() {
        if let Ok(mut ecmds) = commands.get_entity(entity) {
            ecmds.remove::<(ImageNode, PickingInteraction)>();
        }
    }

    for (changed_render_item_ent, render_item) in q_changed_render_items.iter() {
        commands.entity(changed_render_item_ent).insert((
            PickingInteraction::default(),
            ImageNode {
                rect: Some(item_atlas.get_item_rect(items.from_numeric_id(render_item.item_id))),
                image: item_atlas.get_atlas_handle().clone(),
                ..Default::default()
            },
        ));
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// Add systems prior to this if you are having 3d items rendered to the screen and you don't want a 1-frame delay
///
/// Use the `RenderItem` component to render an item in a ui component.
pub enum RenderItemSystemSet {
    /// Turn the `RenderItem` component into an actual UI component on your screen
    RenderItems,
}

pub(super) fn register(app: &mut App) {
    photo_booth::register(app);

    app.configure_sets(Update, RenderItemSystemSet::RenderItems.in_set(UiSystemSet::DoUi))
        .add_systems(
            Update,
            (
                render_items,
                render_cooldowns,
                render_tooltips,
                despawn_orphaned_tooltips,
                reposition_tooltips,
            )
                .chain()
                .in_set(RenderItemSystemSet::RenderItems)
                .run_if(in_state(GameState::Playing).or_else(in_state(GameState::LoadingWorld))),
        )
        .register_type::<CustomHoverTooltip>();

    app.register_type::<RenderItem>();
}
