# NestRS CRUD Macros

Decorator-style procedural macros for [NestRS CRUD](https://crates.io/crates/nestrs-crud).
The generated code calls the `crud` runtime; add `nestrs-crud` to your
application's dependencies and import its re-exports:

```rust
use crud::{Crud, CrudAuth, CrudRoutes};

struct User;

#[Crud(model = User, limit = 20, maxLimit = 100)]
#[CrudAuth(property = "user")]
struct UsersController;

#[CrudRoutes]
impl UsersController {
    #[Override("getOneBase")]
    #[ParsedRequest(0)]
    #[FeatureAction("Read-One")]
    fn get_one(&self) {}
}

UsersController::register_crud_metadata();
UsersController::register_crud_auth_metadata();
UsersController::register_crud_routes_metadata();
```

These registrations are explicit, unlike NestJS decorators. By default,
`Crud` and `CrudAuth` register against the controller's short name; method
decorators register against its fully qualified Rust type name. Set
`target = "..."` to select a different class-level metadata key.

`ParsedRequest` and `ParsedBody` take one nonnegative index (default: 0).
`Override` takes an optional base route name such as `"getOneBase"`. Omit it
to let the runtime infer the base route from the method name.

For NestJS-style parameter placement, omit indices and annotate the parameters
directly. The macro computes zero-based indices without counting `self`:

```rust
#[CrudRoutes]
impl UsersController {
    #[Override("updateOneBase")]
    async fn update_one(&self, #[ParsedRequest] request: CrudRequest, #[ParsedBody] dto: UpdateUserDto) {
        // Update using the prepared request and typed body supplied by your handler.
    }
}
```

## Maintainer releases

The release workflow runs the same checks as pull requests. On the upstream
`main` branch it skips versions already present in the crates.io index, including
yanked versions. For a new version it also verifies `cargo publish --locked
--dry-run`. Configure crates.io Trusted Publishing for this repository,
`release.yml`, and the GitHub environment `crates-io`. No long-lived token is required.

## Native typed overrides

With the matching version of `nestrs-crud` and its `native-http` feature,
opt in with `#[CrudRoutes(native)]`:

```rust,ignore
#[CrudRoutes(native)]
impl UserController {
    #[Override("createOneBase")]
    async fn create(
        &self,
        #[ParsedRequest] request: crud_seaorm::CrudRequest,
        #[ParsedBody] body: CreateUserDto,
    ) -> Result<UserDto, crud::CrudHttpException> {
        self.service.create(request, body).await
    }
}
```

Call `CrudRoutesFactory::native_routes_for(options, Arc::new(controller),
base_executor, trusted_context)` once. The generated binder converts the
prepared request, deserializes the body using serde, and invokes the method with
the existing native route's verb, path and response status. Controller state
comes from application construction/DI; arbitrary method input injection
is not inferred.

A native auto-bound override takes `async fn` with `&self`, no method
generics, and directly annotated parameters. Methods using custom inputs may
keep their `#[Override]` and opt out with `#[ManualOverride]`; bind them with
`native_routes_for_with_fallback`. Existing `#[CrudRoutes]` without `native`
retains metadata-only behavior, including method-level index annotations.
