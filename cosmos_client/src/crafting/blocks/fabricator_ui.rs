//! The menu shared by the basic and advanced fabricators.
//!
//! Laid out like the shop menu:
//! ```text
//! ┌ Basic Fabricator ─────────────────────────────────────────────X ┐
//! │ [ All | Weapons | ... ]  [ Search recipes...                    ] │
//! │ ┌ Recipe ────────────── Makes ── Can make ┐ ┌ Details ──────────┐ │
//! │ │ [ico] Laser Cannon        x1         2  │ │ [icon] Name        │ │
//! │ │       2 Iron Bar · 4 Photonium ...      │ │ Requires: have/need│ │
//! │ │ ...                                     │ │ [-10][-1][ 2 ][+1].│ │
//! │ │                                         │ │ You'll get         │ │
//! │ │                                         │ │ [  Fabricate 2   ] │ │
//! │ └─────────────────────────────────────────┘ └────────────────────┘ │
//! └───────────────────────────────────────────────────────────────────┘
//! ```

use bevy::{ecs::system::SystemParam, picking::hover::PickingInteraction, prelude::*};
use cosmos_core::{
    crafting::{
        blocks::{advanced_fabricator::CraftAdvancedFabricatorRecipeMessage, basic_fabricator::CraftBasicFabricatorRecipeMessage},
        recipes::{
            RecipeItem,
            advanced_fabricator::{AdvancedFabricatorCraftResultMessage, AdvancedFabricatorRecipes},
            basic_fabricator::{BasicFabricatorCraftResultMessage, BasicFabricatorRecipe, BasicFabricatorRecipes},
        },
    },
    inventory::Inventory,
    item::{Item, item_category::ItemCategory},
    netty::{client::LocalPlayer, sync::events::client_event::NettyMessageWriter},
    registry::{Registry, identifiable::Identifiable},
    state::GameState,
};

use crate::{
    input::inputs::CosmosInputs,
    lang::Lang,
    ui::{
        OpenMenu,
        components::{
            Disabled,
            button::{ButtonEvent, ButtonStyles, CosmosButton},
            focus::OnSpawnFocus,
            scrollable_container::ScrollBox,
            text_input::{InputType, PlaceholderText, TextInput},
            window::GuiWindow,
        },
        constants::{
            CONTROL_RADIUS, DISABLED_BUTTON_COLOR, NEGATIVE_COLOR, PANEL_ACCENT, PANEL_DIVIDER, PANEL_INSET_BACKGROUND, PANEL_MUTED_TEXT,
            PANEL_ROW, PANEL_ROW_HOVER, PANEL_SELECTED, PANEL_TEXT, POSITIVE_COLOR, PRIMARY_BUTTON_COLOR, PRIMARY_BUTTON_HOVER_COLOR,
            SECTION_RADIUS,
        },
        font::DefaultFont,
        format::format_number,
        item_renderer::{NoHoverTooltip, RenderItem},
        reactivity::{BindValue, BindValues, ReactableFields, ReactableValue, add_reactable_type},
    },
};

use super::{FabricatorKind, FabricatorMenuSet, OpenFabricatorMenu};

#[derive(SystemParam)]
/// The recipes of every kind of fabricator
struct FabricatorRecipes<'w> {
    basic: Option<Res<'w, BasicFabricatorRecipes>>,
    advanced: Option<Res<'w, AdvancedFabricatorRecipes>>,
}

impl FabricatorRecipes<'_> {
    /// The recipes this kind of fabricator can make. Empty if they haven't been received from the
    /// server yet.
    fn get(&self, kind: FabricatorKind) -> Vec<&BasicFabricatorRecipe> {
        match kind {
            FabricatorKind::Basic => self.basic.as_ref().map(|r| r.iter().collect()),
            FabricatorKind::Advanced => self.advanced.as_ref().map(|r| r.iter().collect()),
        }
        .unwrap_or_default()
    }
}

/// Width of the "Makes" column in the recipe list
const MAKES_COLUMN_WIDTH: f32 = 70.0;
/// Width of the "Can make" column in the recipe list
const CAN_MAKE_COLUMN_WIDTH: f32 = 100.0;

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
/// The category the recipe list is filtered to (`None` = all categories)
struct SelectedCategory(Option<u16>);

#[derive(Component, Debug, Clone, PartialEq, Default)]
/// The recipe whose details are shown
struct SelectedRecipe(Option<BasicFabricatorRecipe>);

#[derive(Component, Debug, Default)]
/// The outcome of the last craft, and if it was successful
struct FabStatus(Option<(String, bool)>);

#[derive(Component, PartialEq, Eq, Default)]
struct RecipeSearch(String);

impl ReactableValue for RecipeSearch {
    fn as_value(&self) -> String {
        self.0.clone()
    }

    fn set_from_value(&mut self, new_value: &str) {
        self.0 = new_value.into();
    }
}

#[derive(Component, Debug, PartialEq, Eq, Default)]
/// How many times the selected recipe will be crafted
struct FabQuantity(u32);

impl ReactableValue for FabQuantity {
    fn as_value(&self) -> String {
        self.0.to_string()
    }

    fn set_from_value(&mut self, new_value: &str) {
        self.0 = new_value.parse().unwrap_or(0);
    }
}

#[derive(Component, Debug, PartialEq, Eq, Default)]
/// The most times the selected recipe can currently be crafted
struct FabMaxQuantity(u32);

impl ReactableValue for FabMaxQuantity {
    fn as_value(&self) -> String {
        self.0.to_string()
    }

    fn set_from_value(&mut self, new_value: &str) {
        self.0 = new_value.parse().unwrap_or(0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextField {
    DetailName,
    YoullGet,
    ConfirmLabel,
    Status,
}

#[derive(Component, Debug, Clone, Copy)]
/// A piece of text in the menu that is updated based on its state
struct FabText {
    ui: Entity,
    field: TextField,
}

#[derive(Component, Debug, Clone, Copy)]
/// Only displayed when a recipe is (or isn't) selected
struct DetailToggle {
    ui: Entity,
    visible_when_selected: bool,
}

#[derive(Component, Debug)]
struct DetailIcon(Entity);

#[derive(Component, Debug)]
struct RecipeList(Entity);

#[derive(Component, Debug)]
struct RequirementsList(Entity);

#[derive(Component, Debug)]
struct RecipeRow {
    ui: Entity,
    recipe: BasicFabricatorRecipe,
}

#[derive(Component, Debug)]
struct CategoryTab {
    ui: Entity,
    category: Option<u16>,
}

#[derive(Component, Debug)]
struct ConfirmButton(Entity);

#[derive(Debug, Clone, Copy)]
enum QuantityChange {
    Add(i64),
    Max,
}

#[derive(Component, Debug)]
struct QuantityButton {
    ui: Entity,
    change: QuantityChange,
}

fn text_font(font: &DefaultFont, size: f32) -> TextFont {
    TextFont {
        font: font.get().into(),
        font_size: FontSize::Px(size),
        ..Default::default()
    }
}

fn count_owned(inventory: &Inventory, item_id: u16) -> u32 {
    inventory
        .iter()
        .flatten()
        .filter(|x| x.item_id() == item_id)
        .map(|x| x.quantity() as u32)
        .sum()
}

/// How many times this recipe can be crafted with the given inventory
fn max_crafts(recipe: &BasicFabricatorRecipe, inventory: &Inventory) -> u32 {
    recipe.max_can_create(inventory.iter().flatten()) / (recipe.output.quantity.max(1) as u32)
}

fn populate_menu(
    mut commands: Commands,
    q_added_menu: Query<(Entity, &OpenFabricatorMenu), Added<OpenFabricatorMenu>>,
    font: Res<DefaultFont>,
    recipes: FabricatorRecipes,
    items: Res<Registry<Item>>,
    categories: Res<Registry<ItemCategory>>,
    category_lang: Res<Lang<ItemCategory>>,
) {
    for (ui, fab_menu) in q_added_menu.iter() {
        let crafting_recipes = recipes.get(fab_menu.kind);

        let mut categories = categories
            .iter()
            .filter(|c| {
                crafting_recipes.iter().any(|r| {
                    items
                        .from_numeric_id(r.output.item)
                        .category()
                        .is_some_and(|n| n == c.unlocalized_name())
                })
            })
            .collect::<Vec<_>>();
        categories.sort_by_key(|k| k.unlocalized_name());

        commands
            .entity(ui)
            .insert((
                OpenMenu::new(0),
                GuiWindow {
                    title: fab_menu.kind.title().into(),
                    body_styles: Node {
                        flex_direction: FlexDirection::Column,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                Node {
                    width: Val::Px(1100.0),
                    max_width: Val::Percent(92.0),
                    height: Val::Px(720.0),
                    max_height: Val::Percent(90.0),
                    margin: UiRect::AUTO,
                    ..Default::default()
                },
                SelectedCategory::default(),
                SelectedRecipe::default(),
                FabStatus::default(),
                RecipeSearch::default(),
                FabQuantity::default(),
                FabMaxQuantity::default(),
            ))
            .with_children(|p| {
                // Toolbar
                p.spawn((
                    Name::new("Toolbar"),
                    Node {
                        padding: UiRect::axes(Val::Px(24.0), Val::Px(16.0)),
                        column_gap: Val::Px(16.0),
                        align_items: AlignItems::Center,
                        ..Default::default()
                    },
                ))
                .with_children(|p| {
                    p.spawn((
                        Name::new("Category Tabs"),
                        BackgroundColor(PANEL_INSET_BACKGROUND),
                        Node {
                            padding: UiRect::all(Val::Px(4.0)),
                            column_gap: Val::Px(4.0),
                            flex_shrink: 0.0,
                            border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS + 2.0)),
                            ..Default::default()
                        },
                    ))
                    .with_children(|p| {
                        let tabs = std::iter::once((None, "All".to_owned())).chain(
                            categories
                                .iter()
                                .map(|c| (Some(c.id()), category_lang.get_name_or_unlocalized(*c).to_owned())),
                        );

                        for (category, label) in tabs {
                            p.spawn((
                                Name::new(format!("{label} Tab")),
                                CategoryTab { ui, category },
                                CosmosButton::default(),
                                BorderColor::all(Color::NONE),
                                Node {
                                    height: Val::Px(40.0),
                                    padding: UiRect::horizontal(Val::Px(14.0)),
                                    border: UiRect::all(Val::Px(1.0)),
                                    border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                                    ..Default::default()
                                },
                            ))
                            .observe(on_click_category_tab)
                            .with_children(|p| {
                                p.spawn((Text::new(label), text_font(&font, 17.0), TextColor(PANEL_TEXT), Pickable::IGNORE));
                            });
                        }
                    });

                    p.spawn((
                        Name::new("Search"),
                        OnSpawnFocus,
                        BindValues::single(BindValue::<RecipeSearch>::new(ui, ReactableFields::Value)),
                        TextInput {
                            input_type: InputType::Text { max_length: Some(32) },
                            ..Default::default()
                        },
                        PlaceholderText::from("Search recipes..."),
                        text_font(&font, 18.0),
                        TextColor(PANEL_TEXT),
                        BackgroundColor(PANEL_INSET_BACKGROUND),
                        BorderColor::all(PANEL_DIVIDER),
                        Node {
                            flex_grow: 1.0,
                            min_width: Val::Px(160.0),
                            padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                            ..Default::default()
                        },
                    ));
                });

                // Body
                p.spawn((
                    Name::new("Body"),
                    Node {
                        flex_grow: 1.0,
                        min_height: Val::Px(0.0),
                        padding: UiRect::new(Val::Px(24.0), Val::Px(24.0), Val::Px(0.0), Val::Px(24.0)),
                        column_gap: Val::Px(24.0),
                        ..Default::default()
                    },
                ))
                .with_children(|p| {
                    build_recipe_list(p, ui, &font);
                    build_details(p, ui, &font);
                });
            });
    }
}

fn build_recipe_list(p: &mut ChildSpawnerCommands, ui: Entity, font: &DefaultFont) {
    p.spawn((
        Name::new("Recipe List Section"),
        BackgroundColor(PANEL_INSET_BACKGROUND),
        Node {
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            flex_direction: FlexDirection::Column,
            border_radius: BorderRadius::all(Val::Px(SECTION_RADIUS)),
            padding: UiRect::all(Val::Px(8.0)),
            ..Default::default()
        },
    ))
    .with_children(|p| {
        p.spawn((
            Name::new("Column Headers"),
            Node {
                padding: UiRect::new(Val::Px(12.0), Val::Px(28.0), Val::Px(6.0), Val::Px(8.0)),
                column_gap: Val::Px(12.0),
                ..Default::default()
            },
        ))
        .with_children(|p| {
            let header = |p: &mut ChildSpawnerCommands, text: &str, width: Option<f32>| {
                p.spawn((
                    Text::new(text),
                    text_font(font, 16.0),
                    TextColor(PANEL_MUTED_TEXT),
                    TextLayout::justify(if width.is_some() { Justify::Right } else { Justify::Left }),
                    Node {
                        flex_grow: if width.is_none() { 1.0 } else { 0.0 },
                        width: width.map(Val::Px).unwrap_or(Val::Auto),
                        ..Default::default()
                    },
                ));
            };

            header(p, "Recipe", None);
            header(p, "Makes", Some(MAKES_COLUMN_WIDTH));
            header(p, "Can make", Some(CAN_MAKE_COLUMN_WIDTH));
        });

        p.spawn((
            Name::new("Recipes Scroll"),
            ScrollBox::default(),
            Node {
                flex_grow: 1.0,
                min_height: Val::Px(0.0),
                ..Default::default()
            },
        ))
        .with_children(|p| {
            p.spawn((
                Name::new("Recipes"),
                RecipeList(ui),
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(4.0),
                    padding: UiRect::right(Val::Px(8.0)),
                    ..Default::default()
                },
            ));
        });
    });
}

fn build_details(p: &mut ChildSpawnerCommands, ui: Entity, font: &DefaultFont) {
    p.spawn((
        Name::new("Details"),
        BackgroundColor(PANEL_INSET_BACKGROUND),
        Node {
            width: Val::Px(380.0),
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Column,
            border_radius: BorderRadius::all(Val::Px(SECTION_RADIUS)),
            padding: UiRect::all(Val::Px(20.0)),
            ..Default::default()
        },
    ))
    .with_children(|p| {
        p.spawn((
            Name::new("No Selection"),
            DetailToggle {
                ui,
                visible_when_selected: false,
            },
            Node {
                flex_grow: 1.0,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..Default::default()
            },
        ))
        .with_children(|p| {
            p.spawn((
                Text::new("Select a recipe to see what it needs."),
                text_font(font, 20.0),
                TextColor(PANEL_MUTED_TEXT),
                TextLayout::justify(Justify::Center),
            ));
        });

        p.spawn((
            Name::new("Selection"),
            DetailToggle {
                ui,
                visible_when_selected: true,
            },
            Node {
                display: Display::None,
                flex_grow: 1.0,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(10.0),
                ..Default::default()
            },
        ))
        .with_children(|p| {
            p.spawn(Node {
                column_gap: Val::Px(16.0),
                align_items: AlignItems::Center,
                margin: UiRect::bottom(Val::Px(6.0)),
                ..Default::default()
            })
            .with_children(|p| {
                p.spawn((
                    Name::new("Selected Recipe Icon"),
                    DetailIcon(ui),
                    NoHoverTooltip,
                    BackgroundColor(PANEL_INSET_BACKGROUND),
                    Node {
                        width: Val::Px(96.0),
                        height: Val::Px(96.0),
                        flex_shrink: 0.0,
                        border_radius: BorderRadius::all(Val::Px(10.0)),
                        ..Default::default()
                    },
                ));

                p.spawn((
                    FabText {
                        ui,
                        field: TextField::DetailName,
                    },
                    Text::new(""),
                    text_font(font, 26.0),
                    TextColor(PANEL_TEXT),
                    Node {
                        flex_grow: 1.0,
                        min_width: Val::Px(0.0),
                        ..Default::default()
                    },
                ));
            });

            p.spawn((Text::new("Requires"), text_font(font, 18.0), TextColor(PANEL_MUTED_TEXT)));

            p.spawn((
                Name::new("Requirements"),
                RequirementsList(ui),
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(6.0),
                    ..Default::default()
                },
            ));

            p.spawn((
                BackgroundColor(PANEL_DIVIDER),
                Node {
                    height: Val::Px(1.0),
                    margin: UiRect::vertical(Val::Px(6.0)),
                    ..Default::default()
                },
            ));

            p.spawn((Text::new("Quantity"), text_font(font, 18.0), TextColor(PANEL_MUTED_TEXT)));

            p.spawn(Node {
                column_gap: Val::Px(6.0),
                align_items: AlignItems::Stretch,
                height: Val::Px(42.0),
                ..Default::default()
            })
            .with_children(|p| {
                let qty_btn = |p: &mut ChildSpawnerCommands, label: &str, change: QuantityChange, width: f32| {
                    p.spawn((
                        Name::new(format!("Quantity {label}")),
                        QuantityButton { ui, change },
                        Node {
                            width: Val::Px(width),
                            flex_shrink: 0.0,
                            border_radius: BorderRadius::all(Val::Px(6.0)),
                            ..Default::default()
                        },
                        CosmosButton {
                            text: Some((label.into(), text_font(font, 16.0), TextColor(PANEL_TEXT))),
                            button_styles: Some(ButtonStyles::subtle()),
                            ..Default::default()
                        },
                    ))
                    .observe(on_click_quantity_button);
                };

                qty_btn(p, "-10", QuantityChange::Add(-10), 42.0);
                qty_btn(p, "-1", QuantityChange::Add(-1), 36.0);

                p.spawn((
                    Name::new("Quantity Input"),
                    BindValues::new(vec![BindValue::<FabQuantity>::new(ui, ReactableFields::Value)]),
                    BindValues::new(vec![BindValue::<FabMaxQuantity>::new(ui, ReactableFields::Max)]),
                    TextInput {
                        input_type: InputType::Integer {
                            min: 0,
                            max: u32::MAX as i64,
                        },
                        ..Default::default()
                    },
                    text_font(font, 20.0),
                    TextColor(PANEL_TEXT),
                    BackgroundColor(PANEL_INSET_BACKGROUND),
                    BorderColor::all(PANEL_DIVIDER),
                    Node {
                        flex_grow: 1.0,
                        min_width: Val::Px(0.0),
                        padding: UiRect::axes(Val::Px(8.0), Val::Px(6.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(6.0)),
                        ..Default::default()
                    },
                ));

                qty_btn(p, "+1", QuantityChange::Add(1), 36.0);
                qty_btn(p, "+10", QuantityChange::Add(10), 42.0);
                qty_btn(p, "Max", QuantityChange::Max, 52.0);
            });

            // Pushes the total + confirm button to the bottom
            p.spawn(Node {
                flex_grow: 1.0,
                ..Default::default()
            });

            p.spawn(Node {
                justify_content: JustifyContent::SpaceBetween,
                column_gap: Val::Px(12.0),
                ..Default::default()
            })
            .with_children(|p| {
                p.spawn((Text::new("You'll get"), text_font(font, 18.0), TextColor(PANEL_MUTED_TEXT)));
                p.spawn((
                    FabText {
                        ui,
                        field: TextField::YoullGet,
                    },
                    Text::new(""),
                    text_font(font, 20.0),
                    TextColor(PANEL_TEXT),
                    TextLayout::justify(Justify::Right),
                ));
            });

            p.spawn((
                Name::new("Fabricate Button"),
                ConfirmButton(ui),
                CosmosButton {
                    submit_control: Some(CosmosInputs::PerformCraft),
                    ..Default::default()
                },
                BackgroundColor(DISABLED_BUTTON_COLOR),
                Node {
                    height: Val::Px(56.0),
                    margin: UiRect::top(Val::Px(6.0)),
                    border_radius: BorderRadius::all(Val::Px(10.0)),
                    ..Default::default()
                },
            ))
            .observe(on_confirm)
            .with_children(|p| {
                p.spawn((
                    FabText {
                        ui,
                        field: TextField::ConfirmLabel,
                    },
                    Text::new(""),
                    text_font(font, 24.0),
                    TextColor(PANEL_TEXT),
                    Pickable::IGNORE,
                ));
            });

            p.spawn((
                FabText {
                    ui,
                    field: TextField::Status,
                },
                Text::new(""),
                text_font(font, 16.0),
                TextColor(PANEL_MUTED_TEXT),
                TextLayout::justify(Justify::Center),
                Node {
                    min_height: Val::Px(20.0),
                    ..Default::default()
                },
            ));
        });
    });
}

fn on_click_category_tab(ev: On<ButtonEvent>, q_tab: Query<&CategoryTab>, mut q_selected: Query<&mut SelectedCategory>) {
    let Ok(tab) = q_tab.get(ev.0) else {
        return;
    };

    if let Ok(mut selected) = q_selected.get_mut(tab.ui) {
        selected.set_if_neq(SelectedCategory(tab.category));
    }
}

fn on_click_recipe_row(ev: On<ButtonEvent>, q_row: Query<&RecipeRow>, mut q_ui: Query<(&mut SelectedRecipe, &mut FabQuantity)>) {
    let Ok(row) = q_row.get(ev.0) else {
        return;
    };

    let Ok((mut selected, mut quantity)) = q_ui.get_mut(row.ui) else {
        return;
    };

    if selected.0.as_ref() != Some(&row.recipe) {
        selected.0 = Some(row.recipe.clone());
        // This will be clamped down to 0 if they can't craft any
        quantity.set_if_neq(FabQuantity(1));
    }
}

fn on_click_quantity_button(ev: On<ButtonEvent>, q_btn: Query<&QuantityButton>, mut q_ui: Query<(&mut FabQuantity, &FabMaxQuantity)>) {
    let Ok(btn) = q_btn.get(ev.0) else {
        return;
    };

    let Ok((mut quantity, max)) = q_ui.get_mut(btn.ui) else {
        return;
    };

    let new_qty = match btn.change {
        QuantityChange::Add(delta) => (quantity.0 as i64 + delta).clamp(0, max.0 as i64) as u32,
        QuantityChange::Max => max.0,
    };

    quantity.set_if_neq(FabQuantity(new_qty));
}

fn on_confirm(
    ev: On<ButtonEvent>,
    q_btn: Query<&ConfirmButton>,
    mut q_ui: Query<(&OpenFabricatorMenu, &SelectedRecipe, &FabQuantity, &mut FabStatus)>,
    mut nevw_craft_basic: NettyMessageWriter<CraftBasicFabricatorRecipeMessage>,
    mut nevw_craft_advanced: NettyMessageWriter<CraftAdvancedFabricatorRecipeMessage>,
) {
    let Ok(btn) = q_btn.get(ev.0) else {
        return;
    };

    let Ok((fab_menu, selected, quantity, mut status)) = q_ui.get_mut(btn.0) else {
        return;
    };

    let Some(recipe) = &selected.0 else {
        return;
    };

    if quantity.0 == 0 {
        return;
    }

    let block = fab_menu.block;
    let recipe = recipe.clone();
    // The server expects the number of items to create, not the number of crafts
    let quantity = quantity.0 * recipe.output.quantity as u32;

    match fab_menu.kind {
        FabricatorKind::Basic => {
            nevw_craft_basic.write(CraftBasicFabricatorRecipeMessage { block, recipe, quantity });
        }
        FabricatorKind::Advanced => {
            nevw_craft_advanced.write(CraftAdvancedFabricatorRecipeMessage { block, recipe, quantity });
        }
    }

    status.0 = None;
}

fn handle_craft_results(
    mut nevr_craft_basic: MessageReader<BasicFabricatorCraftResultMessage>,
    mut nevr_craft_advanced: MessageReader<AdvancedFabricatorCraftResultMessage>,
    mut q_ui: Query<(&OpenFabricatorMenu, &mut FabStatus)>,
    items: Res<Registry<Item>>,
    lang: Res<Lang<Item>>,
) {
    // (block, item crafted, quantity crafted, leftover)
    let results = nevr_craft_basic
        .read()
        .map(|ev| (ev.block, ev.item_crafted, ev.quantity, ev.leftover))
        .chain(
            nevr_craft_advanced
                .read()
                .map(|ev| (ev.block, ev.item_crafted, ev.quantity, ev.leftover)),
        );

    for (block, item_crafted, quantity, leftover) in results {
        let Some((_, mut status)) = q_ui.iter_mut().find(|(menu, _)| menu.block == block) else {
            continue;
        };

        let name = lang.get_name_or_unlocalized(items.from_numeric_id(item_crafted));

        status.0 = Some(if leftover != 0 {
            (
                format!("Not enough inventory space for {} more {name}.", format_number(leftover as u64)),
                false,
            )
        } else {
            (format!("Fabricated {} × {name}.", format_number(quantity as u64)), true)
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn rebuild_recipe_list(
    mut commands: Commands,
    q_ui: Query<(&OpenFabricatorMenu, Ref<SelectedCategory>, Ref<RecipeSearch>)>,
    q_changed_inventory: Query<(), (With<LocalPlayer>, Changed<Inventory>)>,
    q_inventory: Query<&Inventory, With<LocalPlayer>>,
    q_list: Query<(Entity, &RecipeList)>,
    recipes: FabricatorRecipes,
    items: Res<Registry<Item>>,
    categories: Res<Registry<ItemCategory>>,
    lang: Res<Lang<Item>>,
    font: Res<DefaultFont>,
) {
    let Ok(inventory) = q_inventory.single() else {
        return;
    };
    let inventory_changed = !q_changed_inventory.is_empty();

    for (list_ent, list) in q_list.iter() {
        let Ok((fab_menu, category, search)) = q_ui.get(list.0) else {
            continue;
        };

        // These are also "changed" when the menu is first created, which fills the list
        if !category.is_changed() && !search.is_changed() && !inventory_changed {
            continue;
        }

        let ui = list.0;
        let selected_cat = category.0.map(|c| categories.from_numeric_id(c));
        let search = search.0.trim().to_lowercase();

        let mut entries = recipes
            .get(fab_menu.kind)
            .into_iter()
            .map(|recipe| {
                let item = items.from_numeric_id(recipe.output.item);
                (recipe, item, lang.get_name_or_unlocalized(item))
            })
            .filter(|(_, item, name)| {
                selected_cat.is_none_or(|c| item.category().is_some_and(|item_c| c.unlocalized_name() == item_c))
                    && (search.is_empty() || name.to_lowercase().contains(&search))
            })
            .collect::<Vec<_>>();

        entries.sort_by_key(|(_, _, name)| name.to_lowercase());

        commands.entity(list_ent).despawn_related::<Children>().with_children(|p| {
            if entries.is_empty() {
                p.spawn((
                    Text::new(if search.is_empty() {
                        "There are no recipes in this category."
                    } else {
                        "No recipes match your search."
                    }),
                    text_font(&font, 18.0),
                    TextColor(PANEL_MUTED_TEXT),
                    Node {
                        margin: UiRect::all(Val::Px(16.0)),
                        ..Default::default()
                    },
                ));
                return;
            }

            for (recipe, _, name) in entries {
                let can_make = max_crafts(recipe, inventory);

                let inputs = recipe
                    .inputs
                    .iter()
                    .map(|input| {
                        let RecipeItem::Item(id) = input.item;
                        format!("{} {}", input.quantity, lang.get_name_or_unlocalized(items.from_numeric_id(id)))
                    })
                    .collect::<Vec<_>>()
                    .join(" · ");

                p.spawn((
                    Name::new(format!("Recipe ({name})")),
                    RecipeRow {
                        ui,
                        recipe: recipe.clone(),
                    },
                    CosmosButton::default(),
                    BackgroundColor(PANEL_ROW),
                    BorderColor::all(Color::NONE),
                    Node {
                        padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)),
                        column_gap: Val::Px(12.0),
                        align_items: AlignItems::Center,
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(CONTROL_RADIUS)),
                        ..Default::default()
                    },
                ))
                .observe(on_click_recipe_row)
                .with_children(|p| {
                    p.spawn((
                        RenderItem {
                            item_id: recipe.output.item,
                        },
                        NoHoverTooltip,
                        Pickable::IGNORE,
                        Node {
                            width: Val::Px(48.0),
                            height: Val::Px(48.0),
                            flex_shrink: 0.0,
                            ..Default::default()
                        },
                    ));

                    p.spawn((
                        Pickable::IGNORE,
                        Node {
                            flex_grow: 1.0,
                            min_width: Val::Px(0.0),
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(2.0),
                            ..Default::default()
                        },
                    ))
                    .with_children(|p| {
                        p.spawn((Text::new(name), text_font(&font, 20.0), TextColor(PANEL_TEXT), Pickable::IGNORE));
                        p.spawn((
                            Text::new(inputs),
                            text_font(&font, 14.0),
                            TextColor(PANEL_MUTED_TEXT),
                            Pickable::IGNORE,
                        ));
                    });

                    p.spawn((
                        Text::new(format!("x{}", recipe.output.quantity)),
                        text_font(&font, 18.0),
                        TextColor(PANEL_MUTED_TEXT),
                        TextLayout::justify(Justify::Right),
                        Pickable::IGNORE,
                        Node {
                            width: Val::Px(MAKES_COLUMN_WIDTH),
                            flex_shrink: 0.0,
                            ..Default::default()
                        },
                    ));

                    p.spawn((
                        Text::new(format_number(can_make as u64 * recipe.output.quantity as u64)),
                        text_font(&font, 18.0),
                        TextColor(if can_make == 0 { NEGATIVE_COLOR } else { PANEL_TEXT }),
                        TextLayout::justify(Justify::Right),
                        Pickable::IGNORE,
                        Node {
                            width: Val::Px(CAN_MAKE_COLUMN_WIDTH),
                            flex_shrink: 0.0,
                            ..Default::default()
                        },
                    ));
                });
            }
        });
    }
}

fn rebuild_requirements(
    mut commands: Commands,
    q_ui: Query<(Ref<SelectedRecipe>, Ref<FabQuantity>)>,
    q_changed_inventory: Query<(), (With<LocalPlayer>, Changed<Inventory>)>,
    q_inventory: Query<&Inventory, With<LocalPlayer>>,
    q_list: Query<(Entity, &RequirementsList)>,
    items: Res<Registry<Item>>,
    lang: Res<Lang<Item>>,
    font: Res<DefaultFont>,
) {
    let Ok(inventory) = q_inventory.single() else {
        return;
    };
    let inventory_changed = !q_changed_inventory.is_empty();

    for (list_ent, list) in q_list.iter() {
        let Ok((selected, quantity)) = q_ui.get(list.0) else {
            continue;
        };

        if !selected.is_changed() && !quantity.is_changed() && !inventory_changed {
            continue;
        }

        let Some(recipe) = &selected.0 else {
            continue;
        };

        // Show what one craft needs when nothing is being crafted
        let crafts = quantity.0.max(1);

        commands.entity(list_ent).despawn_related::<Children>().with_children(|p| {
            for input in recipe.inputs.iter() {
                let RecipeItem::Item(item_id) = input.item;
                let have = count_owned(inventory, item_id);
                let need = input.quantity as u32 * crafts;

                p.spawn(Node {
                    column_gap: Val::Px(12.0),
                    align_items: AlignItems::Center,
                    ..Default::default()
                })
                .with_children(|p| {
                    p.spawn((
                        RenderItem { item_id },
                        NoHoverTooltip,
                        Node {
                            width: Val::Px(32.0),
                            height: Val::Px(32.0),
                            flex_shrink: 0.0,
                            ..Default::default()
                        },
                    ));
                    p.spawn((
                        Text::new(lang.get_name_or_unlocalized(items.from_numeric_id(item_id))),
                        text_font(&font, 18.0),
                        TextColor(PANEL_TEXT),
                        Node {
                            flex_grow: 1.0,
                            min_width: Val::Px(0.0),
                            ..Default::default()
                        },
                    ));
                    p.spawn((
                        Text::new(format_number(have as u64)),
                        text_font(&font, 18.0),
                        TextColor(if have >= need { POSITIVE_COLOR } else { NEGATIVE_COLOR }),
                    ));
                    p.spawn((
                        Text::new(format!("/ {}", format_number(need as u64))),
                        text_font(&font, 18.0),
                        TextColor(PANEL_MUTED_TEXT),
                    ));
                });
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn update_display(
    mut commands: Commands,
    q_changed_inventory: Query<(), (With<LocalPlayer>, Changed<Inventory>)>,
    q_inventory: Query<&Inventory, With<LocalPlayer>>,
    mut q_ui: Query<(Entity, Ref<SelectedRecipe>, &mut FabQuantity, &mut FabMaxQuantity, Ref<FabStatus>)>,
    mut q_text: Query<(&FabText, &mut Text, &mut TextColor)>,
    mut q_toggle: Query<(&DetailToggle, &mut Node)>,
    q_icon: Query<(Entity, &DetailIcon, Option<&RenderItem>)>,
    q_confirm: Query<(Entity, &ConfirmButton, Has<Disabled>)>,
    items: Res<Registry<Item>>,
    lang: Res<Lang<Item>>,
) {
    let Ok(inventory) = q_inventory.single() else {
        return;
    };
    let inventory_changed = !q_changed_inventory.is_empty();

    for (ui, selected, mut quantity, mut max_quantity, status) in q_ui.iter_mut() {
        if !inventory_changed && !selected.is_changed() && !quantity.is_changed() && !status.is_changed() {
            continue;
        }

        let recipe = selected.0.as_ref();

        let max = recipe.map(|r| max_crafts(r, inventory)).unwrap_or(0);
        max_quantity.set_if_neq(FabMaxQuantity(max));
        if quantity.0 > max {
            quantity.0 = max;
        }
        let quantity = quantity.0;

        let name = recipe
            .map(|r| lang.get_name_or_unlocalized(items.from_numeric_id(r.output.item)).to_owned())
            .unwrap_or_default();
        let items_made = recipe.map(|r| quantity * r.output.quantity as u32).unwrap_or(0);

        let can_confirm = recipe.is_some() && quantity > 0;
        let confirm_label = match recipe {
            None => "Select a recipe".to_owned(),
            Some(_) if max == 0 => "Missing materials".to_owned(),
            Some(_) => format!("Fabricate {}", format_number(items_made as u64)),
        };

        for (confirm_ent, confirm, disabled) in q_confirm.iter() {
            if confirm.0 != ui || disabled != can_confirm {
                continue;
            }
            if can_confirm {
                commands.entity(confirm_ent).remove::<Disabled>();
            } else {
                commands.entity(confirm_ent).insert(Disabled);
            }
        }

        for (fab_text, mut text, mut color) in q_text.iter_mut() {
            if fab_text.ui != ui {
                continue;
            }

            let (value, new_color) = match fab_text.field {
                TextField::DetailName => (name.clone(), None),
                TextField::YoullGet => (format!("{} × {name}", format_number(items_made as u64)), None),
                TextField::ConfirmLabel => (confirm_label.clone(), Some(if can_confirm { PANEL_TEXT } else { PANEL_MUTED_TEXT })),
                TextField::Status => match &status.0 {
                    Some((msg, success)) => (msg.clone(), Some(if *success { POSITIVE_COLOR } else { NEGATIVE_COLOR })),
                    None => (String::new(), None),
                },
            };

            if text.0 != value {
                text.0 = value;
            }
            if let Some(new_color) = new_color {
                color.set_if_neq(TextColor(new_color));
            }
        }

        for (toggle, mut node) in q_toggle.iter_mut() {
            if toggle.ui != ui {
                continue;
            }
            let display = if recipe.is_some() == toggle.visible_when_selected {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        }

        if let Some(recipe) = recipe {
            for (icon_ent, icon, render_item) in q_icon.iter() {
                if icon.0 == ui && render_item.is_none_or(|r| r.item_id != recipe.output.item) {
                    commands.entity(icon_ent).insert(RenderItem {
                        item_id: recipe.output.item,
                    });
                }
            }
        }
    }
}

/// Colors the rows, tabs, and confirm button based on selection & hover state.
///
/// These don't use [`ButtonStyles`] because their colors depend on more than just hover state.
fn style_interactive_elements(
    q_ui: Query<(&SelectedCategory, &SelectedRecipe)>,
    mut q_rows: Query<(&RecipeRow, Option<&PickingInteraction>, &mut BackgroundColor, &mut BorderColor), Without<CategoryTab>>,
    mut q_tabs: Query<(&CategoryTab, Option<&PickingInteraction>, &mut BackgroundColor, &mut BorderColor), Without<RecipeRow>>,
    mut q_confirm: Query<
        (&ConfirmButton, Option<&PickingInteraction>, Has<Disabled>, &mut BackgroundColor),
        (Without<RecipeRow>, Without<CategoryTab>),
    >,
) {
    let hovered = |i: Option<&PickingInteraction>| i.is_some_and(|i| *i != PickingInteraction::None);

    for (row, interaction, mut bg, mut border) in q_rows.iter_mut() {
        let Ok((_, selected)) = q_ui.get(row.ui) else {
            continue;
        };

        let (bg_color, border_color) = if selected.0.as_ref() == Some(&row.recipe) {
            (PANEL_SELECTED, PANEL_ACCENT)
        } else if hovered(interaction) {
            (PANEL_ROW_HOVER, Color::NONE)
        } else {
            (PANEL_ROW, Color::NONE)
        };

        bg.set_if_neq(BackgroundColor(bg_color));
        border.set_if_neq(BorderColor::all(border_color));
    }

    for (tab, interaction, mut bg, mut border) in q_tabs.iter_mut() {
        let Ok((category, _)) = q_ui.get(tab.ui) else {
            continue;
        };

        let (bg_color, border_color) = if category.0 == tab.category {
            (PANEL_SELECTED, PANEL_ACCENT)
        } else if hovered(interaction) {
            (PANEL_ROW_HOVER, Color::NONE)
        } else {
            (Color::NONE, Color::NONE)
        };

        bg.set_if_neq(BackgroundColor(bg_color));
        border.set_if_neq(BorderColor::all(border_color));
    }

    for (_, interaction, disabled, mut bg) in q_confirm.iter_mut() {
        let color = match (disabled, hovered(interaction)) {
            (true, _) => DISABLED_BUTTON_COLOR,
            (false, false) => PRIMARY_BUTTON_COLOR,
            (false, true) => PRIMARY_BUTTON_HOVER_COLOR,
        };

        bg.set_if_neq(BackgroundColor(color));
    }
}

pub(super) fn register(app: &mut App) {
    add_reactable_type::<RecipeSearch>(app);
    add_reactable_type::<FabQuantity>(app);
    add_reactable_type::<FabMaxQuantity>(app);

    app.add_systems(
        Update,
        (
            populate_menu,
            handle_craft_results,
            rebuild_recipe_list,
            rebuild_requirements,
            update_display,
            style_interactive_elements,
        )
            .chain()
            .in_set(FabricatorMenuSet::PopulateMenu)
            .run_if(in_state(GameState::Playing)),
    );
}
