use sqlx::PgPool;
#[tokio::test]
#[ignore = "Local PostgreSQL with migrations required"]
async fn weekly_boundaries_and_occupancy() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    let db = PgPool::connect(&aitutor::env("DATABASE_URL")).await?;
    let mut tx = db.begin().await?;
    sqlx::query("INSERT INTO rooms(name) VALUES('test-slot-42')")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO schedule_entries VALUES('test-slot-42',1,540,600,'test','')")
        .execute(&mut *tx)
        .await?;
    for (time, minutes, expected) in [
        ("2026-12-14 08:00+05", 60, true),
        ("2026-12-14 08:00+05", 61, false),
        ("2026-12-14 09:10+05", 20, false),
        ("2026-12-14 10:00+05", 80, true),
    ] {
        let free=sqlx::query_scalar::<_,bool>("SELECT free FROM availability($1::text::timestamptz,$2,'test') WHERE name='test-slot-42'").bind(time).bind(minutes).fetch_one(&mut *tx).await?;
        assert_eq!(free, expected);
    }
    sqlx::query("INSERT INTO camera_occupancy VALUES('test-slot-42',1,0.9,'2026-12-14 10:00+05')")
        .execute(&mut *tx)
        .await?;
    for (present, age, expected) in [(1, 3, false), (0, 5, true), (0, 21, false)] {
        sqlx::query("UPDATE camera_occupancy SET present=$1 WHERE room='test-slot-42'")
            .bind(present)
            .execute(&mut *tx)
            .await?;
        let free=sqlx::query_scalar::<_,bool>("SELECT free FROM availability('2026-12-14 10:00+05'::timestamptz+make_interval(secs=>$1),10,'test') WHERE name='test-slot-42'").bind(age as f64).fetch_one(&mut *tx).await?;
        assert_eq!(free, expected);
    }
    tx.rollback().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "Local PostgreSQL with migrations required"]
async fn owner_exclusion_and_release() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    let db = PgPool::connect(&aitutor::env("DATABASE_URL")).await?;
    let mut tx = db.begin().await?;
    sqlx::query("INSERT INTO rooms(name) VALUES('owner-test-a'),('owner-test-b')")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO users VALUES ('test:owner')")
        .execute(&mut *tx)
        .await?;
    let insert = "INSERT INTO bookings(room,owner,starts,ends) VALUES($1,'test:owner',now(),now()+interval '1 hour')";
    sqlx::query(insert)
        .bind("owner-test-a")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SAVEPOINT attempt").execute(&mut *tx).await?;
    let error = sqlx::query(insert)
        .bind("owner-test-b")
        .execute(&mut *tx)
        .await
        .unwrap_err();
    assert_eq!(
        error.as_database_error().and_then(|d| d.constraint()),
        Some("bookings_one_per_owner")
    );
    sqlx::query("ROLLBACK TO SAVEPOINT attempt")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE bookings SET cancelled=now() WHERE owner='test:owner'")
        .execute(&mut *tx)
        .await?;
    sqlx::query(insert)
        .bind("owner-test-b")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO bookings(room,owner,starts,ends) VALUES('owner-test-a','test:owner',now()+interval '1 hour',now()+interval '2 hours')").execute(&mut *tx).await?;
    tx.rollback().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "Requires migrated PostgreSQL"]
async fn no_show_and_pause() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    let db = PgPool::connect(&aitutor::env("DATABASE_URL")).await?;
    let mut tx = db.begin().await?;
    for mode in ["empty", "arrived", "blocked", "gap", "cancel"] {
        let room = format!("verify-{mode}");
        sqlx::query("INSERT INTO rooms(name) VALUES($1)")
            .bind(&room)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO users(id) VALUES($1)")
            .bind(&room)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO bookings(room,owner,starts,ends) VALUES($1,$1,now()-interval '13 minutes',now()+interval '20 minutes')").bind(&room).execute(&mut *tx).await?;
        for i in 0..=80 {
            if mode == "gap" && i == 30 {
                continue;
            }
            if mode == "gap" && i == 31 {
                continue;
            }
            sqlx::query("INSERT INTO camera_occupancy(room,present,confidence,seen,fault) VALUES($1,$2,0.9,now()-make_interval(secs=>$3),$4) ON CONFLICT(room) DO UPDATE SET present=excluded.present,seen=excluded.seen,fault=excluded.fault").bind(&room).bind(if mode=="arrived"&&i==50{1i16}else{0}).bind(((80-i)*10) as f64).bind((mode=="blocked"&&i==79).then_some("blocked")).execute(&mut *tx).await?;
        }
        if mode == "cancel" {
            sqlx::query("UPDATE bookings SET reason='self',cancelled=now() WHERE owner=$1")
                .bind(&room)
                .execute(&mut *tx)
                .await?;
        }
        let n = sqlx::query_scalar::<_, i32>("SELECT cleanup_room($1)")
            .bind(&room)
            .fetch_one(&mut *tx)
            .await?;
        assert_eq!(n, i32::from(mode == "empty"), "{mode}");
        let blocked=sqlx::query_scalar::<_,bool>("SELECT coalesce(blocked_until>now()+interval '299 seconds',false) FROM users WHERE id=$1").bind(&room).fetch_one(&mut *tx).await?;
        assert_eq!(blocked, mode == "cancel");
    }
    tx.rollback().await?;
    Ok(())
}
