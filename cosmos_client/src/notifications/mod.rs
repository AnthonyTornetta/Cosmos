//! Client-side notification processing

use bevy::prelude::*;
use cosmos_core::notifications::{Notification, NotificationKind};

use crate::ui::message::{HudMessage, HudMessages};

fn on_recv_notification(mut hud_msgs: ResMut<HudMessages>, mut evr_notification: MessageReader<Notification>) {
    for not in evr_notification.read() {
        hud_msgs.display_message(match not.kind() {
            NotificationKind::Error => HudMessage::error(not.message()),
            NotificationKind::Info => HudMessage::with_string(not.message()),
        });
    }
}

pub(super) fn register(app: &mut App) {
    app.add_systems(Update, on_recv_notification);
}
