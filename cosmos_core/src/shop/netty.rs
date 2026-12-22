//! Messages sent between the client and server to trade with shops.
//!
//! Shops are identified by the entity that has the [`super::Shop`] component. Entities are
//! automatically converted between client and server entities.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::netty::sync::events::netty_event::{IdentifiableMessage, MessageReceiver, NettyMessage, SyncedMessageImpl};

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
/// Why a [`ShopTransactionMessage`] failed
pub enum ShopTransactionError {
    /// The player can't afford this purchase
    InsufficientFunds,
    /// The shop doesn't have enough of this item in stock
    NotEnoughStock,
    /// The player doesn't have enough room in their inventory to fit the items
    NotEnoughInventorySpace,
    /// The player doesn't have enough of this item to sell
    NotEnoughItems,
    /// The shop isn't willing to buy that many of this item
    ShopWontBuyThatMany,
    /// The shop doesn't buy/sell this item
    ItemNotTraded,
    /// The player is too far away from the shop
    TooFarAway,
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
/// Which direction the items are going in a shop transaction
pub enum ShopTransactionKind {
    /// The player is buying from the shop
    Buy,
    /// The player is selling to the shop
    Sell,
}

#[derive(Message, Debug, Serialize, Deserialize, Clone, Copy)]
/// Sent by the server to tell a client to open a shop's menu.
pub struct OpenShopMessage {
    /// The entity with the [`super::Shop`] component
    pub shop: Entity,
}

impl IdentifiableMessage for OpenShopMessage {
    fn unlocalized_name() -> &'static str {
        "cosmos:open_shop"
    }
}

impl NettyMessage for OpenShopMessage {
    fn event_receiver() -> MessageReceiver {
        MessageReceiver::Client
    }

    #[cfg(feature = "client")]
    fn needs_entity_conversion() -> bool {
        true
    }

    #[cfg(feature = "client")]
    fn convert_entities_server_to_client(self, mapping: &crate::netty::sync::mapping::NetworkMapping) -> Option<Self> {
        Some(Self {
            shop: mapping.client_from_server(&self.shop)?,
        })
    }
}

#[derive(Message, Debug, Serialize, Deserialize, Clone, Copy)]
/// Sent by the client to buy from or sell to a shop.
///
/// The server responds with a [`ShopTransactionResultMessage`].
pub struct ShopTransactionMessage {
    /// The entity with the [`super::Shop`] component
    pub shop: Entity,
    /// Buying or selling
    pub kind: ShopTransactionKind,
    /// The item being bought/sold
    pub item_id: u16,
    /// The amount being bought/sold
    pub quantity: u32,
}

impl IdentifiableMessage for ShopTransactionMessage {
    fn unlocalized_name() -> &'static str {
        "cosmos:shop_transaction"
    }
}

impl NettyMessage for ShopTransactionMessage {
    fn event_receiver() -> MessageReceiver {
        MessageReceiver::Server
    }

    #[cfg(feature = "client")]
    fn needs_entity_conversion() -> bool {
        true
    }

    #[cfg(feature = "client")]
    fn convert_entities_client_to_server(self, mapping: &crate::netty::sync::mapping::NetworkMapping) -> Option<Self> {
        Some(Self {
            shop: mapping.server_from_client(&self.shop)?,
            ..self
        })
    }
}

#[derive(Message, Debug, Serialize, Deserialize, Clone, Copy)]
/// Sent by the server in response to a [`ShopTransactionMessage`].
///
/// Changes to the shop's stock are not included here, since the [`super::Shop`] component is
/// synced separately.
pub struct ShopTransactionResultMessage {
    /// The entity with the [`super::Shop`] component
    pub shop: Entity,
    /// Buying or selling
    pub kind: ShopTransactionKind,
    /// The item that was bought/sold
    pub item_id: u16,
    /// The amount that was bought/sold
    pub quantity: u32,
    /// The credits spent (buying) or earned (selling) if this was successful
    pub result: Result<u64, ShopTransactionError>,
}

impl IdentifiableMessage for ShopTransactionResultMessage {
    fn unlocalized_name() -> &'static str {
        "cosmos:shop_transaction_result"
    }
}

impl NettyMessage for ShopTransactionResultMessage {
    fn event_receiver() -> MessageReceiver {
        MessageReceiver::Client
    }

    #[cfg(feature = "client")]
    fn needs_entity_conversion() -> bool {
        true
    }

    #[cfg(feature = "client")]
    fn convert_entities_server_to_client(self, mapping: &crate::netty::sync::mapping::NetworkMapping) -> Option<Self> {
        Some(Self {
            shop: mapping.client_from_server(&self.shop)?,
            ..self
        })
    }
}

pub(super) fn register(app: &mut App) {
    app.add_netty_message::<OpenShopMessage>()
        .add_netty_message::<ShopTransactionMessage>()
        .add_netty_message::<ShopTransactionResultMessage>();
}
