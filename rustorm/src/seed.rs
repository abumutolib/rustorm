/// Trait for seeding initial data into the database (blocking provider).
///
/// Similar to EF Core's `HasData()` / `OnModelCreating` seeding.
///
/// ```no_run
/// # use rustorm::prelude::*;
/// # #[derive(Entity)] struct User { #[primary_key] #[auto_increment] id: i32, name: String }
/// struct AppSeeder;
///
/// impl DbSeeder for AppSeeder {
///     fn seed(ctx: &mut DbContext) -> OrmResult<()> {
///         ctx.set::<User>().add(&User { id: 0, name: "Admin".into() })?;
///         Ok(())
///     }
/// }
/// # fn run(ctx: &mut DbContext) -> OrmResult<()> {
/// ctx.seed::<AppSeeder>()?;
/// # Ok(()) }
/// ```
pub trait DbSeeder {
    fn seed(ctx: &mut crate::context::DbContext) -> crate::error::OrmResult<()>;
}
