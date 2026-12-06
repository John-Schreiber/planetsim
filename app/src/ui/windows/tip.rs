//! Screen-edge-clamped hover tips for UI nodes and the tree of life.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::EDGE;

/// Hover text for this node.
#[derive(Component)]
#[require(Hovered)]
pub(crate) struct Tip(pub(crate) String);

#[derive(Component)]
pub(super) struct TipBox;

pub(super) fn spawn_tip(mut commands: Commands, fonts: Res<crate::ui::UiFonts>) {
    use crate::ui::{bright, line, panel_bg};
    commands
        .spawn((
            TipBox,
            Node {
                position_type: PositionType::Absolute,
                max_width: Val::Px(460.0),
                padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::px(3.0, 3.0, 3.0, 3.0),
                display: Display::None,
                ..default()
            },
            BackgroundColor(panel_bg().with_alpha(0.97)),
            BorderColor::all(line()),
            GlobalZIndex(30),
            bevy::picking::Pickable::IGNORE,
        ))
        .with_children(|t| {
            t.spawn((
                Text::new(""),
                fonts.regular(12.0),
                TextColor(bright()),
                bevy::picking::Pickable::IGNORE,
            ));
        });
}

pub(super) fn show_tip(
    tips: Query<(&Tip, &Hovered, &InheritedVisibility)>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut tip_box: Query<(&mut Node, &ComputedNode, &Children), With<TipBox>>,
    mut text: Query<&mut Text>,
) {
    let Ok((mut node, computed, children)) = tip_box.single_mut() else { return };
    let hovered = tips.iter().find(|(t, h, v)| h.get() && v.get() && !t.0.is_empty()).map(|(t, ..)| t.0.as_str());
    let (Some(tip), Ok(window)) = (hovered, window.single()) else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        return;
    };
    let Some(cursor) = window.cursor_position() else { return };
    if let Some(&child) = children.first()
        && let Ok(mut t) = text.get_mut(child)
        && t.0 != tip
    {
        t.0 = tip.to_string();
    }
    // Below right of the pointer, flipped to stay on screen.
    let size = computed.size() * computed.inverse_scale_factor();
    let screen = Vec2::new(window.width(), window.height());
    let mut p = cursor + Vec2::new(14.0, 16.0);
    if p.x + size.x > screen.x - EDGE {
        p.x = cursor.x - 14.0 - size.x;
    }
    if p.y + size.y > screen.y - EDGE {
        p.y = cursor.y - 10.0 - size.y;
    }
    node.left = Val::Px(p.x.max(EDGE));
    node.top = Val::Px(p.y.max(EDGE));
    node.display = Display::Flex;
}
