-- Fixture database for M6 meta-command tests.
-- Apply with: psql "$PGX_TEST_URL" -f pgx-db/tests/fixtures/schema.sql
-- Drop with:  psql "$PGX_TEST_URL" -c 'drop schema if exists fixture cascade'

drop schema if exists fixture cascade;
create schema fixture;
-- Tests set `search_path` per connection so psql-style visibility includes
-- fixture relations; the fixture itself does not change database defaults.

create table fixture.users (
    id   serial primary key,
    name text not null,
    email text
);

create table fixture.orders (
    id      serial primary key,
    user_id integer not null references fixture.users (id),
    total   numeric(10, 2) not null default 0
);

create index orders_user_idx on fixture.orders (user_id);

create view fixture.user_names as
    select id, name from fixture.users;

create sequence fixture.user_no;

insert into fixture.users (name, email) values
    ('ada', 'ada@example.com'),
    ('linus', null);

insert into fixture.orders (user_id, total) values
    (1, 19.99),
    (1, 4.50),
    (2, 100.00);