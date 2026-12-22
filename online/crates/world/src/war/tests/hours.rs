use super::scene::{DAY, HOUR, MINUTE};
use super::{Governor, Scene};
use claudius_protocol::{CityId, ClientMessage, MarchState, ReplyValue, RequestError};

impl Scene {
    async fn set_window(&self, (account, city): Governor, start_minute: u16) -> Result<ReplyValue, RequestError> {
        self.request(account, ClientMessage::SetSiegeWindow { request: 1, city, start_minute }).await
    }

    async fn window(&self, city: CityId) -> u16 {
        self.unit().await.city(city).await.unwrap().unwrap().siege_window_start
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_siege_begins_only_within_the_hours() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    scene.march(roma, capua.1, &[16], None).await;
    // it arrives at 13:00 and the hours begin at 19:00
    scene.after(HOUR).await;
    let seen = scene.only_march(roma.0).await;
    assert_eq!(seen.state, MarchState::Waiting);
    assert_eq!(scene.only_march(capua.0).await, seen);
    scene.after(6 * HOUR - 1).await;
    assert_eq!(scene.battles().await, []);
    scene.after(1).await;
    let battle = scene.battle().await;
    assert_eq!(scene.only_march(roma.0).await.state, MarchState::Fighting(battle));
    assert_eq!(scene.only_march(capua.0).await.state, MarchState::Fighting(battle));
    // another one arrives at 22:59:59, and the next one a second too late
    scene.finish(battle, &[]).await;
    let nola = scene.city("Nola", (700, 500)).await;
    for (seconds, state) in [(4 * HOUR - 1, "fights"), (DAY, "waits")] {
        let ostia = scene.city(&format!("Ostia {state}"), (200, 500)).await;
        scene.after(seconds - HOUR).await;
        scene.march(ostia, nola.1, &[16], None).await;
        scene.after(HOUR).await;
        let is_fighting = matches!(scene.only_march(ostia.0).await.state, MarchState::Fighting(_));
        assert_eq!(is_fighting, state == "fights");
        if is_fighting {
            scene.finish(scene.battle().await, &[]).await;
            scene.after(1).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn other_hours_take_two_days() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    assert_eq!(scene.set_window(roma, 1440).await, Err(RequestError::Invalid));
    assert_eq!(scene.set_window((roma.0, 99), 0).await, Err(RequestError::NotFound));
    assert_eq!(scene.set_window((roma.0, capua.1), 0).await, Err(RequestError::NotYours));
    // the answer is the same with an army at the gates and without
    scene.march(roma, capua.1, &[16], None).await;
    scene.after(HOUR).await;
    for governor in [roma, capua] {
        assert_eq!(scene.set_window(governor, 14 * 60).await, Ok(ReplyValue::Done));
        assert_eq!(scene.set_window(governor, 15 * 60).await, Err(RequestError::Cooldown));
        assert_eq!(scene.window(governor.1).await, 19 * 60);
    }
    scene.after(6 * HOUR).await;
    let battle = scene.battle().await;
    scene.finish(battle, &[]).await;
    scene.after(2 * DAY - 6 * HOUR - 1).await;
    assert_eq!(scene.window(capua.1).await, 19 * 60);
    scene.outgoing();
    scene.after(1).await;
    assert_eq!(scene.window(capua.1).await, 14 * 60);
    let published = format!("{:?}", scene.outgoing());
    assert_eq!(published.matches("siege_window_start: 840").count(), 2, "everybody hears about it: {published}");
    assert_eq!(scene.set_window(capua, 0).await, Err(RequestError::Cooldown));
    scene.after(5 * DAY - 1).await;
    assert_eq!(scene.set_window(capua, 0).await, Err(RequestError::Cooldown));
    scene.after(1).await;
    assert_eq!(scene.set_window(capua, 0).await, Ok(ReplyValue::Done));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_city_chooses_its_hours_at_once() {
    let scene = Scene::new().await;
    let (roma, _) = scene.two_cities().await;
    let mut unit = scene.unit().await;
    crate::war::protect_new_city(&unit, roma.1).await.unwrap();
    unit.publish_city(roma.1).await.unwrap();
    unit.commit().await.unwrap();
    assert_eq!(scene.shield(roma.1).await, Some(5 * DAY));
    assert_eq!(scene.set_window(roma, 5).await, Ok(ReplyValue::Done));
    assert_eq!(scene.window(roma.1).await, 5);
    assert_eq!(scene.set_window(roma, 6).await, Err(RequestError::Cooldown));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_army_that_waits_hears_about_the_new_hours() {
    let mut scene = Scene::new().await;
    let (roma, capua) = scene.two_cities().await;
    scene.set_window(capua, 14 * 60).await.unwrap();
    scene.after(2 * DAY - 30 * MINUTE).await;
    scene.march(roma, capua.1, &[16], None).await;
    // it arrives at 12:30 of the third day, when the change has just come into force
    scene.after(HOUR + 90 * MINUTE - 1).await;
    assert_eq!(scene.only_march(roma.0).await.state, MarchState::Waiting);
    scene.after(1).await;
    scene.battle().await;
}
