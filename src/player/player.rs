use crate::GameCamera;
use bevy::app::{App, Plugin, Startup};
use bevy::asset::AssetServer;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use std::time::Duration;

#[derive(Component)]
pub struct PlayerPlugin;

#[derive(Component)]
struct Player;

#[derive(Component)]
struct MoveTarget {
    position: Vec3,
}

#[derive(Component)]
struct MoveSpeed(f32);

/// Tracks the current animation state on the AnimationPlayer child entity.
#[derive(Component, PartialEq)]
enum CharacterAnimState {
    Idle,
    Walking,
}

/// Stores the entity that holds the AnimationPlayer so other systems can drive it.
#[derive(Resource)]
struct AnimationPlayerEntity(Entity);

impl Plugin for PlayerPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, bootstrap).add_systems(
            Update,
            (
                setup_scene_animations,
                handle_mouse_click,
                move_player_to_target,
                rotate_player_toward_target,
                update_animation_state,
            ),
        );
    }
}

fn bootstrap(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut graphs: ResMut<Assets<AnimationGraph>>,
) {
    let idle_clip = asset_server.load("Adventurer.glb#Animation22");
    let walk_clip = asset_server.load("Adventurer.glb#Animation13");
    let run_clip = asset_server.load("Adventurer.glb#Animation12");

    let mut graph = AnimationGraph::new();
    let idle = graph.add_clip(idle_clip, 1.0, graph.root);
    let walk = graph.add_clip(walk_clip, 1.0, graph.root);
    let run = graph.add_clip(run_clip, 1.0, graph.root);
    let graph_handle = graphs.add(graph);

    commands.spawn((
        MoveSpeed(8.0),
        SceneRoot(asset_server.load("Adventurer.glb#Scene0")),
        Transform::from_xyz(0.0, 0.0, 0.0),
        Player,
    ));

    commands.insert_resource(Animations {
        graph: graph_handle,
        idle,
        walk,
        run,
    });
}

fn handle_mouse_click(
    mut commands: Commands,
    mouse_button: Res<ButtonInput<MouseButton>>,
    window_query: Query<&Window, With<PrimaryWindow>>,
    camera_query: Query<(&Camera, &GlobalTransform), With<GameCamera>>,
    player_query: Query<Entity, With<Player>>,
) {
    if !mouse_button.just_pressed(MouseButton::Left) {
        return;
    }
    let Ok(window) = window_query.single() else {
        return;
    };
    let Some(cursor_pos) = window.cursor_position() else {
        return;
    };
    let Ok((camera, cam_transform)) = camera_query.single() else {
        return;
    };
    let Ok(player_entity) = player_query.single() else {
        return;
    };

    let Ok(ray) = camera.viewport_to_world(cam_transform, cursor_pos) else {
        return;
    };
    let Some(hit_point) = ray_ground_intersection(ray, 0.0) else {
        return;
    };

    commands.entity(player_entity).insert(MoveTarget {
        position: hit_point,
    });
}

fn rotate_player_toward_target(
    mut query: Query<(&mut Transform, &MoveTarget), With<Player>>,
    time: Res<Time>,
) {
    let Ok((mut transform, target)) = query.single_mut() else {
        return;
    };

    let current_pos = transform.translation;
    let target_pos = target.position;

    let direction = Vec3::new(
        target_pos.x - current_pos.x,
        0.0,
        target_pos.z - current_pos.z,
    );

    if direction.length_squared() < 0.01 {
        return;
    }

    let target_rotation = Transform::default()
        .looking_at(-direction, Vec3::Y)
        .rotation;

    // Smooth rotation
    transform.rotation = transform
        .rotation
        .slerp(target_rotation, 10.0 * time.delta_secs());
}

fn move_player_to_target(
    mut commands: Commands,
    mut query: Query<(Entity, &mut Transform, &MoveTarget, &MoveSpeed), With<Player>>,
    time: Res<Time>,
) {
    let Ok((entity, mut transform, target, speed)) = query.single_mut() else {
        return;
    };

    // Work in XZ plane, keep Y fixed
    let current = Vec3::new(transform.translation.x, 0.0, transform.translation.z);
    let destination = Vec3::new(target.position.x, 0.0, target.position.z);
    let direction = destination - current;
    let distance = direction.length();

    if distance < 0.1 {
        commands.entity(entity).remove::<MoveTarget>();
        return;
    }

    let step = direction.normalize() * speed.0 * time.delta_secs();

    if step.length() > distance {
        transform.translation.x = target.position.x;
        transform.translation.z = target.position.z;
        commands.entity(entity).remove::<MoveTarget>();
    } else {
        transform.translation.x += step.x;
        transform.translation.z += step.z;
    }
}

/// Intersect a ray with a horizontal plane at the given Y height
fn ray_ground_intersection(ray: Ray3d, ground_y: f32) -> Option<Vec3> {
    let origin = ray.origin;
    let direction = ray.direction.as_vec3();

    // Avoid division by zero — ray is parallel to ground
    if direction.y.abs() < 1e-6 {
        return None;
    }

    let t = (ground_y - origin.y) / direction.y;

    // Only hits in front of the camera
    if t < 0.0 {
        return None;
    }

    Some(origin + direction * t)
}

fn setup_scene_animations(
    mut commands: Commands,
    animations: Res<Animations>,
    mut found_players: Query<
        (Entity, &mut AnimationPlayer),
        (With<AnimationPlayer>, Without<AnimationGraphHandle>),
    >,
) {
    for (entity, mut player) in &mut found_players {
        let mut transitions = AnimationTransitions::new();

        // Short blend duration avoids the T-pose → idle stretch on spawn.
        // A 1-second blend was interpolating from the bind pose, making the
        // shoes (end of the bone chain) appear to elastically snap into place.
        transitions
            .play(&mut player, animations.idle, Duration::from_millis(200))
            .repeat();

        commands.entity(entity).insert((
            AnimationGraphHandle(animations.graph.clone()),
            transitions,
            CharacterAnimState::Idle,
        ));

        // Store the animation player entity so update_animation_state can find it.
        commands.insert_resource(AnimationPlayerEntity(entity));
    }
}

/// Switches between idle and walk animations based on whether the player has a MoveTarget.
///
/// NOTE: If the walk animation (Animation13) has root motion baked in, the
/// character will drift or shoes will still appear elastic because the root
/// bone translation and the code-driven Transform movement fight each other.
/// In that case, re-export the animation from your 3D tool with root motion
/// stripped (bake the motion onto the entity, not the root bone).
fn update_animation_state(
    player_query: Query<Option<&MoveTarget>, With<Player>>,
    animations: Res<Animations>,
    anim_player_entity: Option<Res<AnimationPlayerEntity>>,
    mut anim_players: Query<(
        &mut AnimationPlayer,
        &mut AnimationTransitions,
        &mut CharacterAnimState,
    )>,
) {
    let Some(anim_entity) = anim_player_entity else {
        return;
    };
    let Ok(move_target) = player_query.single() else {
        return;
    };
    let Ok((mut player, mut transitions, mut state)) =
        anim_players.get_mut(anim_entity.0)
    else {
        return;
    };

    let is_moving = move_target.is_some();

    if is_moving && *state == CharacterAnimState::Idle {
        transitions
            .play(&mut player, animations.walk, Duration::from_millis(150))
            .repeat();
        *state = CharacterAnimState::Walking;
    } else if !is_moving && *state == CharacterAnimState::Walking {
        // Transition back to idle so bones (including feet/shoes) return to a
        // neutral standing pose rather than freezing mid-stride.
        transitions
            .play(&mut player, animations.idle, Duration::from_millis(200))
            .repeat();
        *state = CharacterAnimState::Idle;
    }
}

#[derive(Resource)]
struct Animations {
    graph: Handle<AnimationGraph>,
    idle: AnimationNodeIndex,
    walk: AnimationNodeIndex,
    run: AnimationNodeIndex,
}
