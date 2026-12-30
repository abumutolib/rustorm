use rustorm::Entity;

#[derive(Entity)]
struct A {
    #[auto_increment]
    #[sql_default("1")]
    id: i32,
}

fn main() {}
