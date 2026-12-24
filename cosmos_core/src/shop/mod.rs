//! Facilitate the trading of goods
//!
//! A shop is any entity with a [`Shop`] component - currently the block data of shop blocks.
//! [`crate::entities::npc::shop::ShopNPC`]s sell from the shop block on their station. The
//! [`Shop`] component is synced from the server to the clients, so clients always see the shop's
//! current stock.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{
    economy::Credits,
    netty::sync::{IdentifiableComponent, SyncableComponent, sync_component},
};

use self::netty::ShopTransactionError;

pub mod netty;

#[derive(Debug, Serialize, Deserialize, Reflect, Clone, Copy, PartialEq, Eq)]
/// The entries a shop can have
pub enum ShopEntry {
    /// The shop is selling this
    Selling {
        /// The item's id
        item_id: u16,
        /// The maximum amount the shop is selling
        max_quantity_selling: u32,
        /// The price per item
        price_per: u32,
    },
    /// This shop is buying this
    Buying {
        /// The item's id
        item_id: u16,
        /// The maximum amount of this item the shop is buying
        max_quantity_buying: Option<u32>,
        /// The price this shop is willing to pay per item
        price_per: u32,
    },
}

#[derive(Debug, Serialize, Deserialize, Reflect, Default, Component, Clone, PartialEq, Eq)]
/// Something that can be traded with. See the module-level docs.
pub struct Shop {
    /// The name of the shop
    pub name: String,
    /// What the shop is buying/selling
    pub contents: Vec<ShopEntry>,
}

impl IdentifiableComponent for Shop {
    fn get_component_unlocalized_name() -> &'static str {
        "cosmos:shop"
    }
}

impl SyncableComponent for Shop {
    fn get_sync_type() -> crate::netty::sync::SyncType {
        crate::netty::sync::SyncType::ServerAuthoritative
    }
}

impl Shop {
    /// Creates a shop with this name and no contents
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            contents: vec![],
        }
    }

    /// Buys an item from this shop.
    ///
    /// Returns the amount of credits spent, or an error if the purchase was unsuccessful.
    pub fn buy(&mut self, item_id: u16, quantity: u32, credits: &mut Credits) -> Result<u64, ShopTransactionError> {
        let Some((max_quantity_selling, price_per)) = self.contents.iter_mut().find_map(|entry| match entry {
            ShopEntry::Selling {
                item_id: entry_id,
                max_quantity_selling,
                price_per,
            } if *entry_id == item_id => Some((max_quantity_selling, *price_per)),
            _ => None,
        }) else {
            return Err(ShopTransactionError::ItemNotTraded);
        };

        if *max_quantity_selling < quantity {
            return Err(ShopTransactionError::NotEnoughStock);
        }

        let cost = price_per as u64 * quantity as u64;

        if !credits.decrease(cost) {
            return Err(ShopTransactionError::InsufficientFunds);
        }

        *max_quantity_selling -= quantity;

        Ok(cost)
    }

    /// Sells an item to this shop.
    ///
    /// Returns the amount of credits earned, or an error if the selling was unsuccessful.
    pub fn sell(&mut self, item_id: u16, quantity: u32, credits: &mut Credits) -> Result<u64, ShopTransactionError> {
        let Some((max_quantity_buying, price_per)) = self.contents.iter_mut().find_map(|entry| match entry {
            ShopEntry::Buying {
                item_id: entry_id,
                max_quantity_buying,
                price_per,
            } if *entry_id == item_id => Some((max_quantity_buying, *price_per)),
            _ => None,
        }) else {
            return Err(ShopTransactionError::ItemNotTraded);
        };

        if max_quantity_buying.is_some_and(|max| max < quantity) {
            return Err(ShopTransactionError::ShopWontBuyThatMany);
        }

        if let Some(max_qty_buying) = max_quantity_buying {
            *max_qty_buying -= quantity;
        }

        let credits_gain = price_per as u64 * quantity as u64;
        credits.increase(credits_gain);

        Ok(credits_gain)
    }
}

pub(super) fn register(app: &mut App) {
    sync_component::<Shop>(app);

    app.register_type::<Shop>().register_type::<ShopEntry>();

    netty::register(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shop() -> Shop {
        Shop {
            name: "Test".into(),
            contents: vec![
                ShopEntry::Selling {
                    item_id: 1,
                    max_quantity_selling: 10,
                    price_per: 5,
                },
                ShopEntry::Buying {
                    item_id: 2,
                    max_quantity_buying: Some(3),
                    price_per: 4,
                },
            ],
        }
    }

    #[test]
    fn buy() {
        let mut shop = shop();
        let mut credits = Credits::new(100);

        assert_eq!(shop.buy(1, 4, &mut credits), Ok(20));
        assert_eq!(credits.amount(), 80);
        assert_eq!(
            shop.contents[0],
            ShopEntry::Selling {
                item_id: 1,
                max_quantity_selling: 6,
                price_per: 5
            }
        );

        assert_eq!(shop.buy(1, 7, &mut credits), Err(ShopTransactionError::NotEnoughStock));
        assert_eq!(shop.buy(2, 1, &mut credits), Err(ShopTransactionError::ItemNotTraded));

        let mut poor = Credits::new(4);
        assert_eq!(shop.buy(1, 1, &mut poor), Err(ShopTransactionError::InsufficientFunds));
        assert_eq!(poor.amount(), 4);
    }

    #[test]
    fn sell() {
        let mut shop = shop();
        let mut credits = Credits::new(0);

        assert_eq!(shop.sell(2, 2, &mut credits), Ok(8));
        assert_eq!(credits.amount(), 8);
        assert_eq!(shop.sell(2, 2, &mut credits), Err(ShopTransactionError::ShopWontBuyThatMany));
        assert_eq!(shop.sell(1, 1, &mut credits), Err(ShopTransactionError::ItemNotTraded));
        assert_eq!(credits.amount(), 8);
    }
}
