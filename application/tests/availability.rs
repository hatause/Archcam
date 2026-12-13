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
