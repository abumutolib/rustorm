/// Trait for seeding initial data into the database.
///
/// Similar to EF Core's `HasData()` / `OnModelCreating` seeding.
///
/// ```ignore
/// struct AppSeeder;
///
/// impl DbSeeder for AppSeeder {
///     fn seed(ctx: &mut DbContext) -> OrmResult<()> {
///         ctx.set::<User>().add(&User { id: 0, name: "Admin".into() })?;
///         ctx.set::<Role>().add(&Role { id: 0, name: "admin".into() })?;
///         Ok(())
///     }
/// }
///
/// ctx.seed::<AppSeeder>()?;
/// ```
pub trait DbSeeder {
    fn seed(ctx: &mut crate::context::DbContext) -> crate::error::OrmResult<()>;
}
