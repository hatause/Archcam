use super::*;
#[test]
#[ignore = "Use scripts/test-panel.ps1 with an isolated SQLite database"]
fn panel() {
    assert!(env("CAMPUS_DB", "").starts_with("sqlite://target/panel-test-"));
    assert_eq!(env("CAMPUS_BIND", ""), "127.0.0.1:0");
    sqlx::any::install_default_drivers();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async{
        let(tx,rx)=tokio::sync::oneshot::channel();
        let api=tokio::spawn(serve("",move|app|{let _=tx.send(app);}));
        let a=rx.await.unwrap();
        let room="A-101".to_string();
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(snapshot(&a).await.unwrap().d.rooms.len(),15);
        action(&a,Job::Book(room.clone(),80)).await.unwrap();
        let v=snapshot(&a).await.unwrap();
        assert_eq!(v.bookings.len(),1);
        let id=v.bookings[0].id;
        assert_eq!(v.bookings[0].owner,owner());
        action(&a,Job::Cancel(id)).await.unwrap();
        assert!(matches!(action(&a,Job::Book(room.clone(),80)).await,Err(e) if e.code=="cooldown"));
        assert!(snapshot(&a).await.unwrap().bookings.is_empty());
        let path=concat!(env!("CARGO_MANIFEST_DIR"),"/../samples/schedule_sample.xlsx");
        action(&a,Job::Excel(path.into(),"strict".into())).await.unwrap();
        let Update::Table(v,lessons)=action(&a,Job::Read).await.unwrap() else{panic!()};
        assert_eq!(lessons.len(),150);
        action(&a,Job::Save(v,lessons.clone())).await.unwrap();
        assert!(matches!(action(&a,Job::Save(v,lessons)).await,Err(e) if e.code=="stale"));
        action(&a,Job::Rollback).await.unwrap();
        assert_eq!(snapshot(&a).await.unwrap().version,v);
        assert!(matches!(action(&a,Job::Stats(room.clone())).await.unwrap(),Update::Heat(_,h) if !h.is_empty()));
        action(&a,Job::Device(room.clone(),"simulator".into(),0.51)).await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        action(&a,Job::Sim(room.clone(),2)).await.unwrap();
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert_eq!(snapshot(&a).await.unwrap().d.rooms[0].status,"occupied");
        api.abort();
    });
}
