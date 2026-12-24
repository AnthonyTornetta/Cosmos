//! The shop menu. Used by both shop blocks and shop NPCs.
//!
//! The menu displays the [`Shop`] component of the entity it's opened for. That component is
//! synced from the server, so the menu stays up to date as stock changes.
//!
//! Layout:
//! ```text
//! ┌──────────────────────────────────────────────────────────────┐
//! │ Shop Name                                   CREDITS $1,000  X │
//! │ [ Buy | Sell ]  [ Search...                                 ] │
//! │ ┌ Item ─────────────── Stock ── Price ┐ ┌ Details ──────────┐ │
//! │ │ [ico] Laser Cannon    1,000     $20 │ │ [icon] Name        │ │
//! │ │ [ico] Reactor Cell      126     $45 │ │ Price / Stock / Own│ │
//! │ │ ...                                 │ │ [-10][-1][ 6 ][+1].│ │
//! │ │                                     │ │ Total / After      │ │
//! │ │                                     │ │ [      Buy       ] │ │
//! │ └─────────────────────────────────────┘ └────────────────────┘ │
//! └──────────────────────────────────────────────────────────────┘
//! ```

use bevy::{picking::hover::PickingInteraction, prelude::*};
use cosmos_core::{
    economy::Credits,
    ecs::NeedsDespawned,
    inventory::Inventory,
    item::{Item, item_category::ItemCategory},
    netty::{
        client::LocalPlayer,
        sync::events::client_event::{NettyMessageReceived, NettyMessageWriter},
    },
    registry::Registry,
    shop::{
        Shop, ShopEntry,
        netty::{OpenShopMessage, ShopTransactionError, ShopTransactionKind, ShopTransactionMessage, ShopTransactionResultMessage},
    },
    state::GameState,
};

use crate::{
    entities::npc::interact::TalkingToNpc,
    lang::Lang,
    ui::{
        OpenMenu, UiSystemSet,
        components::{
            Disabled,
            button::{ButtonEvent, ButtonStyles, CosmosButton},
            focus::OnSpawnFocus,
            scrollable_container::ScrollBox,
            show_cursor::ShowCursor,
            text_input::{InputType, PlaceholderText, TextInput},
        },
        constants::{
            CREDITS_COLOR, CROSS, NEGATIVE_COLOR, PANEL_ACCENT, PANEL_BACKGROUND, PANEL_DIVIDER, PANEL_INSET_BACKGROUND, PANEL_MUTED_TEXT,
            PANEL_TEXT, POSITIVE_COLOR,
        },
        font::DefaultFont,
        item_renderer::{NoHoverTooltip, RenderItem},
        reactivity::{BindValue, BindValues, ReactableFields, ReactableValue, add_reactable_type},
    },
};

const BUY_COLOR: Color = Color::srgb(0.18, 0.55, 0.35);
const BUY_HOVER_COLOR: Color = Color::srgb(0.22, 0.65, 0.42);
const SELL_COLOR: Color = Color::srgb(0.72, 0.48, 0.14);
const SELL_HOVER_COLOR: Color = Color::srgb(0.84, 0.57, 0.19);
const DISABLED_COLOR: Color = Color::srgba(1.0, 1.0, 1.0, 0.08);
const ROW_COLOR: Color = Color::srgba(1.0, 1.0, 1.0, 0.03);
const ROW_HOVER_COLOR: Color = Color::srgba(1.0, 1.0, 1.0, 0.09);
const SELECTED_COLOR: Color = Color::srgba(0.478, 0.827, 0.863, 0.2);

#[derive(Message, Debug, Clone, Copy)]
/// Opens the shop menu, closing any shop menu that is already open.
///
/// The server can also open a shop menu via [`OpenShopMessage`].
pub struct OpenShopUiMessage {
    /// The entity with the [`Shop`] component
    pub shop: Entity,
    /// The NPC the player is trading with, if they opened this by talking to one. The player is
    /// considered to still be talking to the NPC while this shop is open.
    pub npc: Option<Entity>,
}

#[derive(Component, Debug)]
/// The root of an open shop menu
struct ShopUi {
    /// The entity with the [`Shop`] component. The menu displays this component, so it stays up to
    /// date as the server syncs changes to it.
    shop: Entity,
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ShopMode {
    #[default]
    Buy,
    Sell,
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
struct SelectedItem(Option<u16>);

#[derive(Component, Debug, Default)]
struct ShopStatus {
    /// A transaction was sent to the server and we're waiting on the response
    pending: bool,
    /// The outcome of the last transaction, and if it was successful
    message: Option<(String, bool)>,
}

#[derive(Component, Debug, PartialEq, Eq, Default)]
struct ShopSearch(String);

impl ReactableValue for ShopSearch {
    fn as_value(&self) -> String {
        self.0.clone()
    }

    fn set_from_value(&mut self, new_value: &str) {
        new_value.clone_into(&mut self.0);
    }
}

#[derive(Component, Debug, PartialEq, Eq, Default)]
struct ShopQuantity(u32);

impl ReactableValue for ShopQuantity {
    fn as_value(&self) -> String {
        self.0.to_string()
    }

    fn set_from_value(&mut self, new_value: &str) {
        self.0 = new_value.parse().unwrap_or(0);
    }
}

#[derive(Component, Debug, PartialEq, Eq, Default)]
struct ShopMaxQuantity(u32);

impl ReactableValue for ShopMaxQuantity {
    fn as_value(&self) -> String {
        self.0.to_string()
    }

    fn set_from_value(&mut self, new_value: &str) {
        self.0 = new_value.parse().unwrap_or(0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextField {
    ShopName,
    Credits,
    StockHeader,
    PriceHeader,
    DetailName,
    DetailCategory,
    DetailPrice,
    DetailStockLabel,
    DetailStock,
    DetailOwned,
    Total,
    BalanceAfter,
    Status,
    ConfirmLabel,
}

#[derive(Component, Debug, Clone, Copy)]
/// A piece of text in the shop menu that is updated based on the shop's state
struct ShopText {
    ui: Entity,
    field: TextField,
}

#[derive(Component, Debug, Clone, Copy)]
/// Only displayed when an item is (or isn't) selected
struct DetailToggle {
    ui: Entity,
    visible_when_selected: bool,
}

#[derive(Component, Debug)]
struct DetailIcon(Entity);

#[derive(Component, Debug)]
struct ItemList(Entity);

#[derive(Component, Debug)]
struct ItemRow {
    ui: Entity,
    item_id: u16,
}

#[derive(Component, Debug)]
struct ModeTab {
    ui: Entity,
    mode: ShopMode,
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

#[derive(Component, Debug)]
struct CloseShopButton(Entity);

#[derive(Debug, Clone, Copy)]
/// A shop entry, as seen from the perspective of the current [`ShopMode`].
struct ModeEntry {
    item_id: u16,
    price_per: u32,
    /// For buying, this is the shop's stock. For selling, this is how many the shop will buy
    /// (`None` = unlimited).
    limit: Option<u32>,
}

fn mode_entry(entry: &ShopEntry, mode: ShopMode) -> Option<ModeEntry> {
    match (entry, mode) {
        (
            &ShopEntry::Selling {
                item_id,
                max_quantity_selling,
                price_per,
            },
            ShopMode::Buy,
        ) => Some(ModeEntry {
            item_id,
            price_per,
            limit: Some(max_quantity_selling),
        }),
        (
            &ShopEntry::Buying {
                item_id,
                max_quantity_buying,
                price_per,
            },
            ShopMode::Sell,
        ) => Some(ModeEntry {
            item_id,
            price_per,
            limit: max_quantity_buying,
        }),
        _ => None,
    }
}

fn find_mode_entry(shop: &Shop, mode: ShopMode, item_id: u16) -> Option<ModeEntry> {
    shop.contents
        .iter()
        .filter_map(|e| mode_entry(e, mode))
        .find(|e| e.item_id == item_id)
}

/// Formats a number with thousands separators (1234567 -> "1,234,567")
fn format_number(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i != 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn format_credits(n: u64) -> String {
    format!("${}", format_number(n))
}

fn count_owned(inventory: &Inventory, item_id: u16) -> u32 {
    inventory
        .iter()
        .flatten()
        .filter(|x| x.item_id() == item_id)
        .map(|x| x.quantity() as u32)
        .sum()
}

fn text_font(font: &DefaultFont, size: f32) -> TextFont {
    TextFont {
        font: font.get().into(),
        font_size: FontSize::Px(size),
        ..Default::default()
    }
}

/// Children of buttons shouldn't steal clicks from the button itself
const IGNORE_PICKING: Pickable = Pickable {
    should_block_lower: false,
    is_hoverable: false,
};

fn open_shop_ui(
    mut commands: Commands,
    mut evr_open: MessageReader<OpenShopUiMessage>,
    mut nevr_open: MessageReader<NettyMessageReceived<OpenShopMessage>>,
    q_open_shops: Query<Entity, With<ShopUi>>,
) {
    // Only the most recent one matters
    let Some((shop, npc)) = evr_open
        .read()
        .map(|ev| (ev.shop, ev.npc))
        .chain(nevr_open.read().map(|ev| (ev.shop, None)))
        .last()
    else {
        return;
    };

    for ent in q_open_shops.iter() {
        commands.entity(ent).insert(NeedsDespawned);
    }

    let mut ecmds = commands.spawn((
        Name::new("Shop UI"),
        ShopUi { shop },
        ShopMode::default(),
        SelectedItem::default(),
        ShopStatus::default(),
        ShopSearch::default(),
        ShopQuantity::default(),
        ShopMaxQuantity::default(),
    ));

    if let Some(npc) = npc {
        ecmds.insert(TalkingToNpc(npc));
    }
}

fn build_shop_ui(mut commands: Commands, q_added: Query<Entity, Added<ShopUi>>, font: Res<DefaultFont>) {
    for ui in q_added.iter() {
        let title_font = text_font(&font, 32.0);
        let header_font = text_font(&font, 18.0);
        let body_font = text_font(&font, 20.0);
        let small_font = text_font(&font, 16.0);

        commands
            .entity(ui)
            .insert((
                OpenMenu::new(0),
                ShowCursor,
                GlobalZIndex(5),
                BackgroundColor(PANEL_BACKGROUND),
                BorderColor::all(PANEL_ACCENT),
                Node {
                    width: Val::Px(1100.0),
                    max_width: Val::Percent(92.0),
                    height: Val::Px(720.0),
                    max_height: Val::Percent(90.0),
                    margin: UiRect::AUTO,
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(16.0)),
                    flex_direction: FlexDirection::Column,
                    ..Default::default()
                },
            ))
            .with_children(|p| {
                // Header
                p.spawn((
                    Name::new("Header"),
                    BorderColor::all(PANEL_DIVIDER),
                    Node {
                        padding: UiRect::new(Val::Px(24.0), Val::Px(16.0), Val::Px(16.0), Val::Px(16.0)),
                        border: UiRect::bottom(Val::Px(1.0)),
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        ..Default::default()
                    },
                ))
                .with_children(|p| {
                    p.spawn((
                        Name::new("Shop Name"),
                        ShopText {
                            ui,
                            field: TextField::ShopName,
                        },
                        Text::new(""),
                        title_font.clone(),
                        TextColor(PANEL_TEXT),
                    ));

                    p.spawn(Node {
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(20.0),
                        ..Default::default()
                    })
                    .with_children(|p| {
                        p.spawn(Node {
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::End,
                            ..Default::default()
                        })
                        .with_children(|p| {
                            p.spawn((Text::new("CREDITS"), text_font(&font, 14.0), TextColor(PANEL_MUTED_TEXT)));
                            p.spawn((
                                Name::new("Credits"),
                                ShopText {
                                    ui,
                                    field: TextField::Credits,
                                },
                                Text::new(""),
                                text_font(&font, 28.0),
                                TextColor(CREDITS_COLOR),
                            ));
                        });

                        p.spawn((
                            Name::new("Close Button"),
                            CloseShopButton(ui),
                            Node {
                                width: Val::Px(44.0),
                                height: Val::Px(44.0),
                                border_radius: BorderRadius::all(Val::Px(8.0)),
                                ..Default::default()
                            },
                            CosmosButton {
                                text: Some((CROSS.to_string(), text_font(&font, 24.0), TextColor(PANEL_TEXT))),
                                button_styles: Some(subtle_button_styles()),
                                ..Default::default()
                            },
                        ))
                        .observe(on_close_shop);
                    });
                });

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
                        Name::new("Mode Tabs"),
                        BackgroundColor(PANEL_INSET_BACKGROUND),
                        Node {
                            padding: UiRect::all(Val::Px(4.0)),
                            column_gap: Val::Px(4.0),
                            border_radius: BorderRadius::all(Val::Px(10.0)),
                            ..Default::default()
                        },
                    ))
                    .with_children(|p| {
                        for (mode, label) in [(ShopMode::Buy, "Buy"), (ShopMode::Sell, "Sell")] {
                            p.spawn((
                                Name::new(format!("{label} Tab")),
                                ModeTab { ui, mode },
                                CosmosButton::default(),
                                BorderColor::all(Color::NONE),
                                Node {
                                    width: Val::Px(110.0),
                                    height: Val::Px(40.0),
                                    border: UiRect::all(Val::Px(1.0)),
                                    border_radius: BorderRadius::all(Val::Px(8.0)),
                                    ..Default::default()
                                },
                            ))
                            .observe(on_click_mode_tab)
                            .with_children(|p| {
                                p.spawn((Text::new(label), header_font.clone(), TextColor(PANEL_TEXT), IGNORE_PICKING));
                            });
                        }
                    });

                    p.spawn((
                        Name::new("Search"),
                        OnSpawnFocus,
                        BindValues::single(BindValue::<ShopSearch>::new(ui, ReactableFields::Value)),
                        TextInput {
                            input_type: InputType::Text { max_length: Some(32) },
                            ..Default::default()
                        },
                        PlaceholderText::from("Search items..."),
                        body_font.clone(),
                        TextColor(PANEL_TEXT),
                        BackgroundColor(PANEL_INSET_BACKGROUND),
                        BorderColor::all(PANEL_DIVIDER),
                        Node {
                            flex_grow: 1.0,
                            padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(8.0)),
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
                    // Item list
                    p.spawn((
                        Name::new("Item List Section"),
                        BackgroundColor(PANEL_INSET_BACKGROUND),
                        Node {
                            flex_grow: 1.0,
                            flex_basis: Val::Px(0.0),
                            flex_direction: FlexDirection::Column,
                            border_radius: BorderRadius::all(Val::Px(12.0)),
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
                            p.spawn((
                                Text::new("Item"),
                                small_font.clone(),
                                TextColor(PANEL_MUTED_TEXT),
                                Node {
                                    flex_grow: 1.0,
                                    ..Default::default()
                                },
                            ));
                            p.spawn((
                                ShopText {
                                    ui,
                                    field: TextField::StockHeader,
                                },
                                Text::new(""),
                                small_font.clone(),
                                TextColor(PANEL_MUTED_TEXT),
                                TextLayout::justify(Justify::Right),
                                Node {
                                    width: Val::Px(STOCK_COLUMN_WIDTH),
                                    ..Default::default()
                                },
                            ));
                            p.spawn((
                                ShopText {
                                    ui,
                                    field: TextField::PriceHeader,
                                },
                                Text::new(""),
                                small_font.clone(),
                                TextColor(PANEL_MUTED_TEXT),
                                TextLayout::justify(Justify::Right),
                                Node {
                                    width: Val::Px(PRICE_COLUMN_WIDTH),
                                    ..Default::default()
                                },
                            ));
                        });

                        p.spawn((
                            Name::new("Items Scroll"),
                            ScrollBox::default(),
                            Node {
                                flex_grow: 1.0,
                                min_height: Val::Px(0.0),
                                ..Default::default()
                            },
                        ))
                        .with_children(|p| {
                            p.spawn((
                                Name::new("Items"),
                                ItemList(ui),
                                Node {
                                    flex_direction: FlexDirection::Column,
                                    row_gap: Val::Px(4.0),
                                    padding: UiRect::right(Val::Px(8.0)),
                                    ..Default::default()
                                },
                            ));
                        });
                    });

                    // Details
                    p.spawn((
                        Name::new("Details"),
                        BackgroundColor(PANEL_INSET_BACKGROUND),
                        Node {
                            width: Val::Px(380.0),
                            flex_shrink: 0.0,
                            flex_direction: FlexDirection::Column,
                            border_radius: BorderRadius::all(Val::Px(12.0)),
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
                                Text::new("Select an item to see its details."),
                                body_font.clone(),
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
                            build_details(p, ui, &font);
                        });
                    });
                });
            });
    }
}

const STOCK_COLUMN_WIDTH: f32 = 90.0;
const PRICE_COLUMN_WIDTH: f32 = 110.0;

fn build_details(p: &mut ChildSpawnerCommands, ui: Entity, font: &DefaultFont) {
    let body_font = text_font(font, 20.0);
    let label_font = text_font(font, 18.0);

    p.spawn(Node {
        column_gap: Val::Px(16.0),
        align_items: AlignItems::Center,
        margin: UiRect::bottom(Val::Px(6.0)),
        ..Default::default()
    })
    .with_children(|p| {
        p.spawn((
            Name::new("Selected Item Icon"),
            DetailIcon(ui),
            BackgroundColor(PANEL_INSET_BACKGROUND),
            Node {
                width: Val::Px(96.0),
                height: Val::Px(96.0),
                flex_shrink: 0.0,
                border_radius: BorderRadius::all(Val::Px(10.0)),
                ..Default::default()
            },
        ));

        p.spawn(Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            min_width: Val::Px(0.0),
            row_gap: Val::Px(4.0),
            ..Default::default()
        })
        .with_children(|p| {
            p.spawn((
                ShopText {
                    ui,
                    field: TextField::DetailName,
                },
                Text::new(""),
                text_font(font, 26.0),
                TextColor(PANEL_TEXT),
            ));
            p.spawn((
                ShopText {
                    ui,
                    field: TextField::DetailCategory,
                },
                Text::new(""),
                text_font(font, 16.0),
                TextColor(PANEL_ACCENT),
            ));
        });
    });

    let stat_row =
        |p: &mut ChildSpawnerCommands, label: Option<&str>, label_field: Option<TextField>, value_field: TextField, color: Color| {
            p.spawn(Node {
                justify_content: JustifyContent::SpaceBetween,
                ..Default::default()
            })
            .with_children(|p| {
                let mut label_ecmds = p.spawn((
                    Text::new(label.unwrap_or_default()),
                    label_font.clone(),
                    TextColor(PANEL_MUTED_TEXT),
                ));
                if let Some(field) = label_field {
                    label_ecmds.insert(ShopText { ui, field });
                }
                p.spawn((
                    ShopText { ui, field: value_field },
                    Text::new(""),
                    body_font.clone(),
                    TextColor(color),
                ));
            });
        };

    stat_row(p, Some("Price each"), None, TextField::DetailPrice, CREDITS_COLOR);
    stat_row(p, None, Some(TextField::DetailStockLabel), TextField::DetailStock, PANEL_TEXT);
    stat_row(p, Some("You own"), None, TextField::DetailOwned, PANEL_TEXT);

    divider(p);

    p.spawn((Text::new("Quantity"), label_font.clone(), TextColor(PANEL_MUTED_TEXT)));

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
                    button_styles: Some(subtle_button_styles()),
                    ..Default::default()
                },
            ))
            .observe(on_click_quantity_button);
        };

        qty_btn(p, "-10", QuantityChange::Add(-10), 42.0);
        qty_btn(p, "-1", QuantityChange::Add(-1), 36.0);

        p.spawn((
            Name::new("Quantity Input"),
            BindValues::new(vec![BindValue::<ShopQuantity>::new(ui, ReactableFields::Value)]),
            BindValues::new(vec![BindValue::<ShopMaxQuantity>::new(ui, ReactableFields::Max)]),
            TextInput {
                input_type: InputType::Integer {
                    min: 0,
                    max: u32::MAX as i64,
                },
                ..Default::default()
            },
            body_font.clone(),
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

    // Pushes the totals + confirm button to the bottom
    p.spawn(Node {
        flex_grow: 1.0,
        ..Default::default()
    });

    stat_row(p, Some("Total"), None, TextField::Total, CREDITS_COLOR);
    stat_row(p, Some("Balance after"), None, TextField::BalanceAfter, PANEL_TEXT);

    p.spawn((
        Name::new("Confirm Button"),
        ConfirmButton(ui),
        CosmosButton::default(),
        BackgroundColor(DISABLED_COLOR),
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
            ShopText {
                ui,
                field: TextField::ConfirmLabel,
            },
            Text::new(""),
            text_font(font, 24.0),
            TextColor(PANEL_TEXT),
            IGNORE_PICKING,
        ));
    });

    p.spawn((
        ShopText {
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
}

fn divider(p: &mut ChildSpawnerCommands) {
    p.spawn((
        BackgroundColor(PANEL_DIVIDER),
        Node {
            height: Val::Px(1.0),
            margin: UiRect::vertical(Val::Px(6.0)),
            ..Default::default()
        },
    ));
}

fn subtle_button_styles() -> ButtonStyles {
    ButtonStyles {
        background_color: Color::srgba(1.0, 1.0, 1.0, 0.06),
        foreground_color: PANEL_TEXT,
        hover_background_color: Color::srgba(1.0, 1.0, 1.0, 0.14),
        hover_foreground_color: PANEL_TEXT,
        press_background_color: Color::srgba(1.0, 1.0, 1.0, 0.03),
        press_foreground_color: PANEL_TEXT,
    }
}

fn on_close_shop(ev: On<ButtonEvent>, q_close: Query<&CloseShopButton>, mut commands: Commands) {
    if let Ok(close) = q_close.get(ev.0) {
        commands.entity(close.0).insert(NeedsDespawned);
    }
}

fn on_click_mode_tab(ev: On<ButtonEvent>, q_tab: Query<&ModeTab>, mut q_mode: Query<&mut ShopMode>) {
    let Ok(tab) = q_tab.get(ev.0) else {
        return;
    };

    if let Ok(mut mode) = q_mode.get_mut(tab.ui) {
        mode.set_if_neq(tab.mode);
    }
}

fn on_click_item_row(ev: On<ButtonEvent>, q_row: Query<&ItemRow>, mut q_ui: Query<(&mut SelectedItem, &mut ShopQuantity)>) {
    let Ok(row) = q_row.get(ev.0) else {
        return;
    };

    let Ok((mut selected, mut quantity)) = q_ui.get_mut(row.ui) else {
        return;
    };

    if selected.set_if_neq(SelectedItem(Some(row.item_id))) {
        // This will be clamped down to 0 if they can't buy/sell any
        quantity.set_if_neq(ShopQuantity(1));
    }
}

fn on_click_quantity_button(ev: On<ButtonEvent>, q_btn: Query<&QuantityButton>, mut q_ui: Query<(&mut ShopQuantity, &ShopMaxQuantity)>) {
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

    quantity.set_if_neq(ShopQuantity(new_qty));
}

fn on_confirm(
    ev: On<ButtonEvent>,
    q_btn: Query<&ConfirmButton>,
    mut q_ui: Query<(&ShopUi, &ShopMode, &SelectedItem, &ShopQuantity, &mut ShopStatus)>,
    q_shop: Query<&Shop>,
    mut nevw_transaction: NettyMessageWriter<ShopTransactionMessage>,
) {
    let Ok(btn) = q_btn.get(ev.0) else {
        return;
    };

    let Ok((shop_ui, &mode, selected, quantity, mut status)) = q_ui.get_mut(btn.0) else {
        return;
    };

    if status.pending || quantity.0 == 0 {
        return;
    }

    let Ok(shop) = q_shop.get(shop_ui.shop) else {
        return;
    };

    let Some(entry) = selected.0.and_then(|item_id| find_mode_entry(shop, mode, item_id)) else {
        return;
    };

    nevw_transaction.write(ShopTransactionMessage {
        shop: shop_ui.shop,
        kind: match mode {
            ShopMode::Buy => ShopTransactionKind::Buy,
            ShopMode::Sell => ShopTransactionKind::Sell,
        },
        item_id: entry.item_id,
        quantity: quantity.0,
    });

    status.pending = true;
    status.message = None;
}

fn transaction_error_message(err: ShopTransactionError) -> &'static str {
    match err {
        ShopTransactionError::InsufficientFunds => "You can't afford that.",
        ShopTransactionError::NotEnoughStock => "The shop doesn't have that many in stock.",
        ShopTransactionError::NotEnoughInventorySpace => "You don't have enough inventory space.",
        ShopTransactionError::NotEnoughItems => "You don't have that many to sell.",
        ShopTransactionError::ShopWontBuyThatMany => "The shop won't buy that many.",
        ShopTransactionError::ItemNotTraded => "The shop doesn't trade that item.",
        ShopTransactionError::TooFarAway => "You're too far away from the shop.",
    }
}

fn handle_transaction_results(
    mut nevr_result: MessageReader<NettyMessageReceived<ShopTransactionResultMessage>>,
    mut q_ui: Query<(&ShopUi, &mut ShopStatus)>,
    items: Res<Registry<Item>>,
    lang: Res<Lang<Item>>,
) {
    for ev in nevr_result.read() {
        let Some((_, mut status)) = q_ui.iter_mut().find(|(ui, _)| ui.shop == ev.shop) else {
            continue;
        };

        status.pending = false;
        status.message = Some(match ev.result {
            Ok(credits) => {
                let name = lang.get_name_or_unlocalized(items.from_numeric_id(ev.item_id));
                let verb = match ev.kind {
                    ShopTransactionKind::Buy => "Bought",
                    ShopTransactionKind::Sell => "Sold",
                };

                (
                    format!(
                        "{verb} {} × {name} for {}.",
                        format_number(ev.quantity as u64),
                        format_credits(credits)
                    ),
                    true,
                )
            }
            Err(err) => (transaction_error_message(err).to_owned(), false),
        });
    }
}

/// Closes the menu if the shop goes away (despawned, unloaded, block broken, etc).
fn close_if_shop_gone(mut commands: Commands, q_ui: Query<(Entity, &ShopUi)>, q_shop: Query<(), With<Shop>>) {
    for (ent, ui) in q_ui.iter() {
        if !q_shop.contains(ui.shop) {
            commands.entity(ent).insert(NeedsDespawned);
        }
    }
}

fn on_change_mode(mut q_ui: Query<(Ref<ShopMode>, &mut SelectedItem, &mut ShopQuantity, &mut ShopStatus)>) {
    for (mode, mut selected, mut quantity, mut status) in q_ui.iter_mut() {
        if !mode.is_changed() || mode.is_added() {
            continue;
        }

        selected.set_if_neq(SelectedItem(None));
        quantity.set_if_neq(ShopQuantity(0));
        status.message = None;
    }
}

fn rebuild_item_list(
    mut commands: Commands,
    q_ui: Query<(&ShopUi, Ref<ShopMode>, Ref<ShopSearch>)>,
    q_shop: Query<Ref<Shop>>,
    q_list: Query<(Entity, &ItemList)>,
    items: Res<Registry<Item>>,
    lang: Res<Lang<Item>>,
    font: Res<DefaultFont>,
) {
    for (list_ent, list) in q_list.iter() {
        let Ok((shop_ui, mode, search)) = q_ui.get(list.0) else {
            continue;
        };

        let Ok(shop) = q_shop.get(shop_ui.shop) else {
            continue;
        };

        if !shop.is_changed() && !mode.is_changed() && !search.is_changed() {
            continue;
        }

        let ui = list.0;
        let mode = *mode;
        let search = search.0.trim().to_lowercase();

        let mut entries = shop
            .contents
            .iter()
            .filter_map(|e| mode_entry(e, mode))
            .map(|e| {
                let item = items.from_numeric_id(e.item_id);
                (e, lang.get_name_or_unlocalized(item))
            })
            .filter(|(_, name)| search.is_empty() || name.to_lowercase().contains(&search))
            .collect::<Vec<_>>();

        entries.sort_by_key(|(_, name)| name.to_lowercase());

        commands.entity(list_ent).despawn_related::<Children>().with_children(|p| {
            if entries.is_empty() {
                p.spawn((
                    Text::new(if search.is_empty() {
                        match mode {
                            ShopMode::Buy => "This shop has nothing for sale.",
                            ShopMode::Sell => "This shop isn't buying anything.",
                        }
                    } else {
                        "No items match your search."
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

            for (entry, name) in entries {
                p.spawn((
                    Name::new(format!("Shop Item ({name})")),
                    ItemRow {
                        ui,
                        item_id: entry.item_id,
                    },
                    CosmosButton::default(),
                    BackgroundColor(ROW_COLOR),
                    BorderColor::all(Color::NONE),
                    Node {
                        padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)),
                        column_gap: Val::Px(12.0),
                        align_items: AlignItems::Center,
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(8.0)),
                        ..Default::default()
                    },
                ))
                .observe(on_click_item_row)
                .with_children(|p| {
                    p.spawn((
                        RenderItem { item_id: entry.item_id },
                        NoHoverTooltip,
                        IGNORE_PICKING,
                        Node {
                            width: Val::Px(48.0),
                            height: Val::Px(48.0),
                            flex_shrink: 0.0,
                            ..Default::default()
                        },
                    ));
                    p.spawn((
                        Text::new(name),
                        text_font(&font, 20.0),
                        TextColor(PANEL_TEXT),
                        IGNORE_PICKING,
                        Node {
                            flex_grow: 1.0,
                            min_width: Val::Px(0.0),
                            ..Default::default()
                        },
                    ));
                    p.spawn((
                        Text::new(entry.limit.map(|x| format_number(x as u64)).unwrap_or_else(|| "Any".into())),
                        text_font(&font, 18.0),
                        TextColor(PANEL_MUTED_TEXT),
                        TextLayout::justify(Justify::Right),
                        IGNORE_PICKING,
                        Node {
                            width: Val::Px(STOCK_COLUMN_WIDTH),
                            flex_shrink: 0.0,
                            ..Default::default()
                        },
                    ));
                    p.spawn((
                        Text::new(format_credits(entry.price_per as u64)),
                        text_font(&font, 20.0),
                        TextColor(CREDITS_COLOR),
                        TextLayout::justify(Justify::Right),
                        IGNORE_PICKING,
                        Node {
                            width: Val::Px(PRICE_COLUMN_WIDTH),
                            flex_shrink: 0.0,
                            ..Default::default()
                        },
                    ));
                });
            }
        });
    }
}

/// Colors the rows, tabs, and confirm button based on selection & hover state.
///
/// These don't use [`ButtonStyles`] because their colors depend on more than just hover state.
fn style_interactive_elements(
    q_ui: Query<(&ShopMode, &SelectedItem)>,
    mut q_rows: Query<(&ItemRow, Option<&PickingInteraction>, &mut BackgroundColor, &mut BorderColor), Without<ModeTab>>,
    mut q_tabs: Query<(&ModeTab, Option<&PickingInteraction>, &mut BackgroundColor, &mut BorderColor), Without<ItemRow>>,
    mut q_confirm: Query<
        (&ConfirmButton, Option<&PickingInteraction>, Has<Disabled>, &mut BackgroundColor),
        (Without<ItemRow>, Without<ModeTab>),
    >,
) {
    let hovered = |i: Option<&PickingInteraction>| i.is_some_and(|i| *i != PickingInteraction::None);

    for (row, interaction, mut bg, mut border) in q_rows.iter_mut() {
        let Ok((_, selected)) = q_ui.get(row.ui) else {
            continue;
        };

        let is_selected = selected.0 == Some(row.item_id);
        let (bg_color, border_color) = if is_selected {
            (SELECTED_COLOR, PANEL_ACCENT)
        } else if hovered(interaction) {
            (ROW_HOVER_COLOR, Color::NONE)
        } else {
            (ROW_COLOR, Color::NONE)
        };

        bg.set_if_neq(BackgroundColor(bg_color));
        border.set_if_neq(BorderColor::all(border_color));
    }

    for (tab, interaction, mut bg, mut border) in q_tabs.iter_mut() {
        let Ok((&mode, _)) = q_ui.get(tab.ui) else {
            continue;
        };

        let (bg_color, border_color) = if mode == tab.mode {
            (SELECTED_COLOR, PANEL_ACCENT)
        } else if hovered(interaction) {
            (ROW_HOVER_COLOR, Color::NONE)
        } else {
            (Color::NONE, Color::NONE)
        };

        bg.set_if_neq(BackgroundColor(bg_color));
        border.set_if_neq(BorderColor::all(border_color));
    }

    for (btn, interaction, disabled, mut bg) in q_confirm.iter_mut() {
        let Ok((&mode, _)) = q_ui.get(btn.0) else {
            continue;
        };

        let color = match (disabled, mode, hovered(interaction)) {
            (true, _, _) => DISABLED_COLOR,
            (false, ShopMode::Buy, false) => BUY_COLOR,
            (false, ShopMode::Buy, true) => BUY_HOVER_COLOR,
            (false, ShopMode::Sell, false) => SELL_COLOR,
            (false, ShopMode::Sell, true) => SELL_HOVER_COLOR,
        };

        bg.set_if_neq(BackgroundColor(color));
    }
}

#[allow(clippy::too_many_arguments)]
fn update_shop_display(
    mut commands: Commands,
    q_changed_player: Query<(), (With<LocalPlayer>, Or<(Changed<Credits>, Changed<Inventory>)>)>,
    mut q_ui: Query<(
        Entity,
        &ShopUi,
        Ref<ShopMode>,
        Ref<SelectedItem>,
        &mut ShopQuantity,
        &mut ShopMaxQuantity,
        Ref<ShopStatus>,
    )>,
    q_shop: Query<Ref<Shop>>,
    q_player: Query<(&Credits, &Inventory), With<LocalPlayer>>,
    mut q_text: Query<(&ShopText, &mut Text, &mut TextColor)>,
    mut q_toggle: Query<(&DetailToggle, &mut Node)>,
    q_icon: Query<(Entity, &DetailIcon, Option<&RenderItem>)>,
    q_confirm: Query<(Entity, &ConfirmButton, Has<Disabled>)>,
    (items, item_lang, categories, category_lang): (
        Res<Registry<Item>>,
        Res<Lang<Item>>,
        Res<Registry<ItemCategory>>,
        Res<Lang<ItemCategory>>,
    ),
) {
    let player_changed = !q_changed_player.is_empty();

    let Ok((credits, inventory)) = q_player.single() else {
        return;
    };
    let credits = credits.amount();

    for (ui, shop_ui, mode, selected, mut quantity, mut max_quantity, status) in q_ui.iter_mut() {
        let Ok(shop) = q_shop.get(shop_ui.shop) else {
            continue;
        };

        let ui_changed = shop.is_changed() || mode.is_changed() || selected.is_changed() || quantity.is_changed() || status.is_changed();
        if !ui_changed && !player_changed {
            continue;
        }

        let mode = *mode;
        let entry = selected.0.and_then(|id| find_mode_entry(&shop, mode, id));

        let owned = entry.map(|e| count_owned(inventory, e.item_id)).unwrap_or(0);

        let max = match (entry, mode) {
            (None, _) => 0,
            (Some(e), ShopMode::Buy) => {
                let affordable = credits.checked_div(e.price_per as u64).unwrap_or(u64::MAX);
                (e.limit.unwrap_or(u32::MAX) as u64).min(affordable) as u32
            }
            (Some(e), ShopMode::Sell) => owned.min(e.limit.unwrap_or(u32::MAX)),
        };

        max_quantity.set_if_neq(ShopMaxQuantity(max));
        if quantity.0 > max {
            quantity.0 = max;
        }
        let quantity = quantity.0;

        let total = entry.map(|e| e.price_per as u64 * quantity as u64).unwrap_or(0);
        let balance_after = match mode {
            ShopMode::Buy => credits.saturating_sub(total),
            ShopMode::Sell => credits.saturating_add(total),
        };

        let confirm_label = match (entry, mode) {
            _ if status.pending => "Processing...".to_owned(),
            (None, _) => "Select an item".to_owned(),
            (Some(e), ShopMode::Buy) if max == 0 && e.limit == Some(0) => "Out of stock".to_owned(),
            (Some(_), ShopMode::Buy) if max == 0 => "Can't afford".to_owned(),
            (Some(_), ShopMode::Sell) if max == 0 => "None to sell".to_owned(),
            (Some(_), ShopMode::Buy) => format!("Buy {}", format_number(quantity as u64)),
            (Some(_), ShopMode::Sell) => format!("Sell {}", format_number(quantity as u64)),
        };

        let can_confirm = entry.is_some() && quantity > 0 && !status.pending;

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

        let item = entry.map(|e| items.from_numeric_id(e.item_id));
        let category = item
            .and_then(|i| i.category())
            .and_then(|c| categories.from_id(c))
            .map(|c| category_lang.get_name_or_unlocalized(c).to_owned())
            .unwrap_or_default();

        for (shop_text, mut text, mut color) in q_text.iter_mut() {
            if shop_text.ui != ui {
                continue;
            }

            let (value, new_color) = match shop_text.field {
                TextField::ShopName => (shop.name.clone(), None),
                TextField::Credits => (format_credits(credits), None),
                TextField::StockHeader => (
                    match mode {
                        ShopMode::Buy => "Stock",
                        ShopMode::Sell => "Wants",
                    }
                    .into(),
                    None,
                ),
                TextField::PriceHeader => (
                    match mode {
                        ShopMode::Buy => "Price",
                        ShopMode::Sell => "Pays",
                    }
                    .into(),
                    None,
                ),
                TextField::DetailName => (
                    item.map(|i| item_lang.get_name_or_unlocalized(i).to_owned()).unwrap_or_default(),
                    None,
                ),
                TextField::DetailCategory => (category.clone(), None),
                TextField::DetailPrice => (entry.map(|e| format_credits(e.price_per as u64)).unwrap_or_default(), None),
                TextField::DetailStockLabel => (
                    match mode {
                        ShopMode::Buy => "In stock",
                        ShopMode::Sell => "Shop will buy",
                    }
                    .into(),
                    None,
                ),
                TextField::DetailStock => (
                    entry
                        .map(|e| e.limit.map(|l| format_number(l as u64)).unwrap_or_else(|| "Any amount".into()))
                        .unwrap_or_default(),
                    None,
                ),
                TextField::DetailOwned => (format_number(owned as u64), None),
                TextField::Total => (
                    format!(
                        "{}{}",
                        match mode {
                            ShopMode::Buy => "-",
                            ShopMode::Sell => "+",
                        },
                        format_credits(total)
                    ),
                    None,
                ),
                TextField::BalanceAfter => (format_credits(balance_after), None),
                TextField::ConfirmLabel => (confirm_label.clone(), Some(if can_confirm { PANEL_TEXT } else { PANEL_MUTED_TEXT })),
                TextField::Status => match &status.message {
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
            let display = if entry.is_some() == toggle.visible_when_selected {
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        }

        if let Some(entry) = entry {
            for (icon_ent, icon, render_item) in q_icon.iter() {
                if icon.0 == ui && render_item.is_none_or(|r| r.item_id != entry.item_id) {
                    commands.entity(icon_ent).insert(RenderItem { item_id: entry.item_id });
                }
            }
        }
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
enum ShopLogicSet {
    ShopLogic,
}

pub(super) fn register(app: &mut App) {
    add_reactable_type::<ShopSearch>(app);
    add_reactable_type::<ShopQuantity>(app);
    add_reactable_type::<ShopMaxQuantity>(app);

    app.configure_sets(
        Update,
        ShopLogicSet::ShopLogic
            .before(UiSystemSet::PreDoUi)
            .run_if(in_state(GameState::Playing)),
    );

    app.add_message::<OpenShopUiMessage>().add_systems(
        Update,
        (
            open_shop_ui,
            close_if_shop_gone,
            build_shop_ui,
            handle_transaction_results,
            on_change_mode,
            rebuild_item_list,
            update_shop_display,
            style_interactive_elements,
        )
            .in_set(ShopLogicSet::ShopLogic)
            .chain(),
    );
}

#[cfg(test)]
mod tests {
    use super::format_number;

    #[test]
    fn formats_numbers_with_separators() {
        assert_eq!(format_number(0), "0");
        assert_eq!(format_number(999), "999");
        assert_eq!(format_number(1_000), "1,000");
        assert_eq!(format_number(1_234_567), "1,234,567");
    }
}
