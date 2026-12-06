//! Generic Bevy UI renderer for declarative [`rules::ui::UiPanelSpec`] trees.
//!
//! Each node variant is styled from the active [`crate::ui::theme`] palette and
//! [`crate::ui::UiFonts`]; [`LuauUiButton`] nodes brighten on hover and
//! dispatch string actions (such as `"guide_lineage:<id>"`) on click.

use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use rules::ui::{UiNode, UiPanelSpec, UiRole};

use crate::ui::UiFonts;

/// A clickable button spawned from [`UiNode::Button`].
#[derive(Component, Clone, Debug)]
#[require(Hovered)]
pub(crate) struct LuauUiButton {
    pub(crate) action: String,
}

pub(crate) fn role_color(role: UiRole) -> Color {
    let t = crate::ui::theme::get();
    match role {
        UiRole::Default => t.fg.color(),
        UiRole::Dim => t.dim.color(),
        UiRole::Accent => t.bright.color(),
        UiRole::Warn => t.err.color(),
        UiRole::Good => t.ok.color(),
    }
}

/// Replace `parent`'s children with Bevy UI nodes described by `spec`.
pub(crate) fn render_ui_spec(
    commands: &mut Commands,
    parent: Entity,
    spec: &UiPanelSpec,
    fonts: &UiFonts,
) {
    commands.entity(parent).despawn_related::<Children>();
    commands.entity(parent).with_children(|p| {
        if let Some(title) = spec.title.as_deref().filter(|t| !t.is_empty()) {
            p.spawn((
                Text::new(title),
                fonts.bold(13.0),
                TextColor(role_color(UiRole::Accent)),
            ));
        }
        for node in &spec.nodes {
            spawn_node(p, node, fonts);
        }
    });
}

fn spawn_node(p: &mut ChildSpawnerCommands, node: &UiNode, fonts: &UiFonts) {
    let t = crate::ui::theme::get();
    match node {
        UiNode::Text { text, size, role, bold } => {
            let px = size.unwrap_or(13.0);
            let font = if bold.unwrap_or(false) { fonts.bold(px) } else { fonts.regular(px) };
            p.spawn((
                Text::new(text),
                font,
                TextColor(role_color(role.unwrap_or_default())),
            ));
        }
        UiNode::KeyValue { key, value, role } => {
            p.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Baseline,
                column_gap: Val::Px(8.0),
                ..default()
            })
            .with_children(|row| {
                row.spawn((
                    Text::new(key),
                    fonts.regular(13.0),
                    TextColor(role_color(UiRole::Dim)),
                ));
                row.spawn((
                    Text::new(value),
                    fonts.regular(13.0),
                    TextColor(role_color(role.unwrap_or(UiRole::Accent))),
                ));
            });
        }
        UiNode::Row { gap, children } => {
            p.spawn(Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                column_gap: Val::Px(gap.unwrap_or(8.0)),
                row_gap: Val::Px(2.0),
                ..default()
            })
            .with_children(|row| {
                for child in children {
                    spawn_node(row, child, fonts);
                }
            });
        }
        UiNode::Col { gap, children } => {
            p.spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(gap.unwrap_or(3.0)),
                ..default()
            })
            .with_children(|col| {
                for child in children {
                    spawn_node(col, child, fonts);
                }
            });
        }
        UiNode::Divider => {
            p.spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Px(1.0),
                    margin: UiRect::vertical(Val::Px(3.0)),
                    ..default()
                },
                BackgroundColor(t.line.color()),
            ));
        }
        UiNode::Button { label, action } => {
            p.spawn((
                LuauUiButton { action: action.clone() },
                Hovered::default(),
                Node::default(),
            ))
            .with_children(|b| {
                b.spawn((Text::new(label), fonts.regular(13.0), TextColor(t.fg.color())));
            })
            .observe(on_button_click);
        }
    }
}

fn on_button_click(
    mut ev: On<PointerClick>,
    buttons: Query<&LuauUiButton>,
    link: Res<crate::sim_bridge::simthread::Link>,
) {
    ev.propagate(false);
    let Ok(btn) = buttons.get(ev.event_target()) else { return };
    dispatch_action(&btn.action, &link);
}

fn dispatch_action(action: &str, link: &crate::sim_bridge::simthread::Link) {
    if let Some(id_str) = action.strip_prefix("guide_lineage:")
        && let Ok(node) = id_str.trim().parse::<u32>()
    {
        let _ = link.tx.send(crate::sim_bridge::simthread::Command::FieldGuide(node));
    }
}

type HoveredLuauButtons<'w, 's> = Query<'w, 's, (&'static Hovered, &'static Children), (With<LuauUiButton>, Changed<Hovered>)>;

/// Highlight [`LuauUiButton`] labels when hovered.
pub(crate) fn hover_buttons(
    hovered: HoveredLuauButtons,
    mut colours: Query<&mut TextColor>,
) {
    for (hover, children) in &hovered {
        let colour = if hover.get() { crate::ui::bright() } else { crate::ui::fg() };
        for c in children.iter() {
            if let Ok(mut tc) = colours.get_mut(c)
                && tc.0 != colour
            {
                tc.0 = colour;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_ui_spec_spawns_all_node_variants() {
        let mut world = World::new();
        let fonts = UiFonts {
            regular: Handle::default(),
            bold: Handle::default(),
        };
        let parent = world.spawn(Node::default()).id();
        let spec = UiPanelSpec {
            title: Some("PLACE".into()),
            nodes: vec![
                UiNode::Text { text: "hello".into(), size: Some(12.0), role: Some(UiRole::Dim), bold: Some(true) },
                UiNode::KeyValue { key: "temp".into(), value: "18 °C".into(), role: Some(UiRole::Accent) },
                UiNode::Divider,
                UiNode::Row {
                    gap: Some(8.0),
                    children: vec![UiNode::Col {
                        gap: Some(2.0),
                        children: vec![UiNode::Button { label: "species".into(), action: "guide_lineage:42".into() }],
                    }],
                },
            ],
        };
        {
            let mut commands = world.commands();
            render_ui_spec(&mut commands, parent, &spec, &fonts);
        }
        world.flush();
        let mut q = world.query::<&LuauUiButton>();
        let buttons: Vec<_> = q.iter(&world).collect();
        assert_eq!(buttons.len(), 1);
        assert_eq!(buttons[0].action, "guide_lineage:42");
    }
}

