//! Tests for rules the first cut implemented but left unpinned, found in
//! review of the combat-engine PR: equipment dropping when its carrier dies,
//! equipment HP, and `Effect::Heal`.

mod common;

use akashic_core::{Action, CardInstanceId, Event, Row, UnitId};
use common::{battle, play, unit_named};

/// End the player's turn by declaring no attacks, which resolves the enemy
/// phase and reaps deaths.
fn pass_turn(b: &mut akashic_core::Battle) {
    b.apply(Action::DeclareAttacks(Vec::new())).unwrap();
}

/// Spec §5.6: "When a creature is defeated, its equipment also goes to the
/// discard." `finish_batch` implements this for both the player and creature
/// paths; nothing asserted it.
///
/// Observed through the deck rather than the discard: this deck is short
/// enough that the turn-start reshuffle drains the discard back into it, so
/// "in the discard" and "back in the deck" are the same fact here. What the
/// test pins is that the card is not simply dropped — it is still accounted
/// for, and no longer attached to a dead unit.
#[test]
fn equipment_goes_to_discard_when_its_carrier_dies() {
    let mut b = battle(&["squire", "bow"], &["slime"]);
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    let squire = unit_named(&b, "Squire").id;
    play(&mut b, 1, None, Some(squire.0)).unwrap();
    assert_eq!(
        unit_named(&b, "Squire").equipment,
        vec![CardInstanceId(1)],
        "the bow is equipped"
    );

    pass_turn(&mut b);

    assert!(
        b.units().all(|u| u.name != "Squire"),
        "the squire should be gone after a 6-damage hit"
    );
    // The bow must still be accounted for somewhere: discard or deck.
    let discard: Vec<CardInstanceId> = b.discard().to_vec();
    // It may already have been drawn back into hand by the reshuffle.
    let in_hand = b.hand().contains(&CardInstanceId(1));
    assert!(
        discard.contains(&CardInstanceId(1)) || in_hand,
        "the bow must reach the discard or be reshuffled back, not vanish: discard={discard:?} hand={:?}",
        b.hand()
    );
}

/// Equipment with an `hp` bonus raises both current hp and max_hp.
#[test]
fn equipment_hp_raises_hp_and_max_hp() {
    let mut b = battle(&["squire", "vest"], &["slime"]);
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    let squire = unit_named(&b, "Squire").id;
    let before = unit_named(&b, "Squire");
    let (hp0, max0) = (before.hp, before.max_hp());

    play(&mut b, 1, None, Some(squire.0)).unwrap();
    let after = unit_named(&b, "Squire");
    assert_eq!(after.hp, hp0 + 2, "equipping raises current hp");
    assert_eq!(after.max_hp(), max0 + 2, "equipping raises max hp");
}

/// `Effect::Heal` heals a unit, capped at max_hp. The variant existed with no
/// sample card and no test, so a data file using it shipped untested
/// behaviour.
#[test]
fn heal_restores_a_unit_up_to_max_hp() {
    // golem has 5 hp; the turtle (LowestHp, 4 damage) hits it and it survives.
    let mut b = battle(&["golem", "mend", "mend", "mend"], &["turtle"]);
    // Burn a turn first: a freshly played creature is summoning-sick, and the
    // monster only attacks from its second intent onward.
    pass_turn(&mut b);
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    let golem = unit_named(&b, "Golem").id;
    pass_turn(&mut b);
    let hurt = unit_named(&b, "Golem").hp;
    assert!(hurt < 5, "the golem should be hurt before the heal: {hurt}");

    let ev = play(&mut b, 1, None, Some(golem.0)).unwrap();
    assert!(
        ev.iter()
            .any(|e| matches!(e, Event::Healed { amount: 2, .. })),
        "Mend should heal 2: {ev:?}"
    );
    assert_eq!(unit_named(&b, "Golem").hp, hurt + 2);

    // A second mend clamps rather than exceeding max_hp. Resolve it by id,
    // since playing the first one shifted the hand.
    let second = {
        let hand = b.hand();
        hand.iter()
            .copied()
            .find(|c| b.card_def(*c).name == "Mend")
            .expect("a second Mend is in hand")
    };
    play(&mut b, second.0, None, Some(golem.0)).unwrap();
    let u = unit_named(&b, "Golem");
    assert_eq!(u.hp, u.max_hp(), "heal must clamp at max hp");
}

/// A heal on a unit that is not on the battlefield changes nothing rather than
/// panicking or resurrecting it.
#[test]
fn heal_of_an_absent_unit_is_a_no_op() {
    let mut b = battle(&["squire", "mend"], &["slime"]);
    play(&mut b, 0, Some(Row::Front), None).unwrap();
    let before = unit_named(&b, "Squire").hp;

    // UnitId(99) names nothing.
    let res = b.apply(Action::PlayCard {
        card: CardInstanceId(1),
        row: None,
        target: Some(UnitId(99)),
    });
    // Rejecting it outright is also fine — the point is no panic and no
    // change to the real unit.
    if let Ok(ev) = res {
        assert!(
            !ev.iter().any(|e| matches!(e, Event::Healed { .. })),
            "nothing was healed: {ev:?}"
        );
    }
    assert_eq!(unit_named(&b, "Squire").hp, before);
}
