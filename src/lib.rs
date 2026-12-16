#![allow(non_snake_case)]

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::parse::{Nothing, Parse, ParseStream};
use syn::{
    Attribute, FnArg, ImplItem, ItemImpl, ItemStruct, Lit, LitInt, LitStr, Meta, Result, Token,
    Type, parse_macro_input,
};

#[proc_macro_attribute]
pub fn Crud(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as ItemStruct);
    let options = parse_macro_input!(args as CrudOptionsArgs);
    let ty = &item.ident;
    let (impl_generics, ty_generics, where_clause) = item.generics.split_for_impl();
    let target = options.target.unwrap_or_else(|| ty.to_string());
    let model = match options.model {
        Some(ModelArg::Type(model)) => quote!(::std::any::type_name::<#model>()),
        Some(ModelArg::Name(model)) => quote!(#model),
        None => quote!(::std::any::type_name::<Self>()),
    };
    let validation = options
        .validation
        .map(|value| quote!(options.validation = Some(#value);));
    let limit = options
        .limit
        .map(|value| quote!(options.query.limit = Some(#value);));
    let max_limit = options
        .max_limit
        .map(|value| quote!(options.query.max_limit = Some(#value);));
    let always_paginate = options
        .always_paginate
        .map(|value| quote!(options.query.always_paginate = #value;));
    let soft_delete = options
        .soft_delete
        .map(|value| quote!(options.query.soft_delete = #value;));

    quote! {
        #item

        impl #impl_generics #ty #ty_generics #where_clause {
            pub fn crud_options() -> ::crud::MergedCrudOptions {
                let mut options = ::crud::CrudOptions::new(::crud::ModelOptions::new(#model));
                #validation
                #limit
                #max_limit
                #always_paginate
                #soft_delete
                options.into()
            }

            pub fn register_crud_metadata() {
                ::crud::R::set_crud_options(Self::crud_options(), #target);
            }
        }
    }
    .into()
}

#[proc_macro_attribute]
pub fn CrudAuth(args: TokenStream, input: TokenStream) -> TokenStream {
    let item = parse_macro_input!(input as ItemStruct);
    let options = parse_macro_input!(args as CrudAuthArgs);
    let ty = &item.ident;
    let (impl_generics, ty_generics, where_clause) = item.generics.split_for_impl();
    let target = options.target.unwrap_or_else(|| ty.to_string());
    let property = options
        .property
        .map(|value| quote!(auth.property = Some(#value.to_string());));

    quote! {
        #item

        impl #impl_generics #ty #ty_generics #where_clause {
            pub fn crud_auth_options() -> ::crud::AuthOptions {
                let mut auth = ::crud::AuthOptions::default();
                #property
                auth
            }

            pub fn register_crud_auth_metadata() {
                ::crud::R::set_crud_auth_options(Self::crud_auth_options(), #target);
            }
        }
    }
    .into()
}

#[proc_macro_attribute]
pub fn CrudRoutes(args: TokenStream, input: TokenStream) -> TokenStream {
    parse_macro_input!(args as Nothing);
    let mut item = parse_macro_input!(input as ItemImpl);
    let (impl_generics, _, where_clause) = item.generics.split_for_impl();
    let owner_ty = match item.self_ty.as_ref() {
        Type::Path(path) => path,
        _ => {
            return syn::Error::new_spanned(
                &item.self_ty,
                "CrudRoutes can only decorate impl Type",
            )
            .to_compile_error()
            .into();
        }
    };

    let mut registrations = Vec::new();
    for impl_item in item.items.iter_mut() {
        let ImplItem::Fn(method) = impl_item else {
            continue;
        };
        let method_name = method.sig.ident.to_string();
        let guards = method
            .attrs
            .iter()
            .filter(|attr| attr.path().is_ident("cfg"))
            .cloned()
            .collect::<Vec<_>>();
        let mut retained = Vec::new();
        for attr in method.attrs.drain(..) {
            match crud_method_attr(&attr, &method_name) {
                Ok(Some(expr)) => registrations.push(quote! { #(#guards)* { #expr } }),
                Ok(None) => retained.push(attr),
                Err(err) => return err.to_compile_error().into(),
            }
        }
        method.attrs = retained;
        match crud_parameter_attrs(&mut method.sig.inputs, &method_name) {
            Ok(expressions) => registrations.extend(
                expressions
                    .into_iter()
                    .map(|expr| quote! { #(#guards)* { #expr } }),
            ),
            Err(err) => return err.to_compile_error().into(),
        }
    }

    quote! {
        #item

        impl #impl_generics #owner_ty #where_clause {
            pub fn register_crud_routes_metadata() {
                let target = ::std::any::type_name::<Self>();
                #(#registrations)*
            }
        }
    }
    .into()
}

fn crud_parameter_attrs(
    inputs: &mut syn::punctuated::Punctuated<FnArg, Token![,]>,
    method_name: &str,
) -> Result<Vec<TokenStream2>> {
    let mut registrations = Vec::new();
    let mut has_parsed_body = false;
    let mut has_parsed_request = false;
    for (index, arg) in inputs
        .iter_mut()
        .filter_map(|arg| match arg {
            FnArg::Typed(arg) => Some(arg),
            FnArg::Receiver(_) => None,
        })
        .enumerate()
    {
        let mut retained = Vec::new();
        for attr in arg.attrs.drain(..) {
            let (registered, decorator, expression) = match attr_name(&attr).as_deref() {
                Some("ParsedRequest" | "parsed_request") => (
                    &mut has_parsed_request,
                    "ParsedRequest",
                    parsed_request_registration(method_name, index),
                ),
                Some("ParsedBody" | "parsed_body") => (
                    &mut has_parsed_body,
                    "ParsedBody",
                    quote!(::crud::parsed_body(target, #method_name, #index);),
                ),
                _ => {
                    retained.push(attr);
                    continue;
                }
            };
            if !matches!(&attr.meta, Meta::Path(_))
                && !matches!(&attr.meta, Meta::List(list) if list.tokens.is_empty())
            {
                return Err(syn::Error::new_spanned(
                    attr,
                    format!("{decorator} on a parameter takes no arguments"),
                ));
            }
            if *registered {
                return Err(syn::Error::new_spanned(
                    attr,
                    format!("only one {decorator} parameter is supported per handler"),
                ));
            }
            *registered = true;
            registrations.push(expression);
        }
        arg.attrs = retained;
    }
    Ok(registrations)
}

fn parsed_request_registration(method_name: &str, index: usize) -> TokenStream2 {
    quote! {
        let args = ::crud::R::set_parsed_request_arg(#index);
        ::crud::R::set_route_args(args, target, #method_name);
    }
}

fn crud_method_attr(attr: &Attribute, method_name: &str) -> Result<Option<TokenStream2>> {
    let Some(name) = attr_name(attr) else {
        return Ok(None);
    };
    let handler = method_name.to_owned();
    let tokens = match name.as_str() {
        "Override" | "override_route" => {
            let route_expr = match optional_arg::<LitStr>(attr)? {
                None => quote!(None),
                Some(route) => {
                    let variant = match route.value().as_str() {
                        "getManyBase" => quote!(GetManyBase),
                        "getOneBase" => quote!(GetOneBase),
                        "createOneBase" => quote!(CreateOneBase),
                        "createManyBase" => quote!(CreateManyBase),
                        "updateOneBase" => quote!(UpdateOneBase),
                        "replaceOneBase" => quote!(ReplaceOneBase),
                        "deleteOneBase" => quote!(DeleteOneBase),
                        "recoverOneBase" => quote!(RecoverOneBase),
                        _ => return Err(syn::Error::new_spanned(route, "unknown CRUD base route")),
                    };
                    quote!(Some(::crud::BaseRouteName::#variant))
                }
            };
            quote!(::crud::override_route(target, #handler, #route_expr);)
        }
        "ParsedBody" | "parsed_body" => {
            let index = decorator_index(attr)?;
            quote!(::crud::parsed_body(target, #handler, #index);)
        }
        "ParsedRequest" | "parsed_request" => {
            let index = decorator_index(attr)?;
            parsed_request_registration(&handler, index)
        }
        "FeatureAction" | "feature_action" => {
            let action = optional_arg::<LitStr>(attr)?
                .ok_or_else(|| syn::Error::new_spanned(attr, "expected a CRUD action string"))?;
            let action_expr = action_expr(&action.value())
                .ok_or_else(|| syn::Error::new_spanned(action, "unknown CRUD action"))?;
            quote!(::crud::R::set_action(#action_expr, target, #handler);)
        }
        _ => return Ok(None),
    };
    Ok(Some(tokens))
}

fn optional_arg<T: Parse>(attr: &Attribute) -> Result<Option<T>> {
    match &attr.meta {
        Meta::Path(_) => Ok(None),
        Meta::List(list) if list.tokens.is_empty() => Ok(None),
        Meta::List(_) => attr.parse_args_with(|input: ParseStream<'_>| {
            let value = input.parse()?;
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            }
            Ok(Some(value))
        }),
        Meta::NameValue(_) => Err(syn::Error::new_spanned(
            attr,
            "use parentheses for decorator arguments",
        )),
    }
}

fn decorator_index(attr: &Attribute) -> Result<usize> {
    optional_arg::<LitInt>(attr)?
        .map(|index| index.base10_parse())
        .transpose()
        .map(|index| index.unwrap_or(0))
}

fn action_expr(action: &str) -> Option<TokenStream2> {
    match action {
        "Read-All" | "ReadAll" | "getManyBase" => Some(quote!(::crud::CrudActions::ReadAll)),
        "Read-One" | "ReadOne" | "getOneBase" => Some(quote!(::crud::CrudActions::ReadOne)),
        "Create-One" | "CreateOne" | "createOneBase" => {
            Some(quote!(::crud::CrudActions::CreateOne))
        }
        "Create-Many" | "CreateMany" | "createManyBase" => {
            Some(quote!(::crud::CrudActions::CreateMany))
        }
        "Update-One" | "UpdateOne" | "updateOneBase" => {
            Some(quote!(::crud::CrudActions::UpdateOne))
        }
        "Replace-One" | "ReplaceOne" | "replaceOneBase" => {
            Some(quote!(::crud::CrudActions::ReplaceOne))
        }
        "Delete-One" | "DeleteOne" | "deleteOneBase" => {
            Some(quote!(::crud::CrudActions::DeleteOne))
        }
        "Recover-One" | "RecoverOne" | "recoverOneBase" => {
            Some(quote!(::crud::CrudActions::RecoverOne))
        }
        _ => None,
    }
}

#[derive(Default)]
struct CrudOptionsArgs {
    model: Option<ModelArg>,
    target: Option<String>,
    validation: Option<bool>,
    limit: Option<usize>,
    max_limit: Option<usize>,
    always_paginate: Option<bool>,
    soft_delete: Option<bool>,
}

enum ModelArg {
    Type(Type),
    Name(String),
}

impl Parse for CrudOptionsArgs {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut options = Self::default();
        while !input.is_empty() {
            let ident: syn::Ident = input.parse()?;
            input.parse::<Token![=]>()?;
            match ident.to_string().as_str() {
                "model" => options.model = Some(parse_model_arg(input)?),
                "target" => options.target = Some(parse_string(input)?),
                "validation" => options.validation = Some(parse_bool(input)?),
                "limit" => options.limit = Some(parse_usize(input)?),
                "max_limit" | "maxLimit" => options.max_limit = Some(parse_usize(input)?),
                "always_paginate" | "alwaysPaginate" => {
                    options.always_paginate = Some(parse_bool(input)?)
                }
                "soft_delete" | "softDelete" => options.soft_delete = Some(parse_bool(input)?),
                _ => return Err(syn::Error::new_spanned(ident, "unsupported Crud option")),
            }
            eat_comma(input)?;
        }
        Ok(options)
    }
}

#[derive(Default)]
struct CrudAuthArgs {
    target: Option<String>,
    property: Option<String>,
}

impl Parse for CrudAuthArgs {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut options = Self::default();
        while !input.is_empty() {
            let ident: syn::Ident = input.parse()?;
            input.parse::<Token![=]>()?;
            match ident.to_string().as_str() {
                "target" => options.target = Some(parse_string(input)?),
                "property" => options.property = Some(parse_string(input)?),
                _ => {
                    return Err(syn::Error::new_spanned(
                        ident,
                        "unsupported CrudAuth option",
                    ));
                }
            }
            eat_comma(input)?;
        }
        Ok(options)
    }
}

fn parse_model_arg(input: ParseStream<'_>) -> Result<ModelArg> {
    if input.peek(Lit) {
        Ok(ModelArg::Name(parse_string(input)?))
    } else {
        Ok(ModelArg::Type(input.parse()?))
    }
}

fn parse_string(input: ParseStream<'_>) -> Result<String> {
    input.parse::<Lit>()?.require_string()
}

fn parse_bool(input: ParseStream<'_>) -> Result<bool> {
    match input.parse::<Lit>()? {
        Lit::Bool(value) => Ok(value.value),
        lit => Err(syn::Error::new_spanned(lit, "expected boolean literal")),
    }
}

fn parse_usize(input: ParseStream<'_>) -> Result<usize> {
    match input.parse::<Lit>()? {
        Lit::Int(value) => value.base10_parse(),
        lit => Err(syn::Error::new_spanned(lit, "expected integer literal")),
    }
}

fn eat_comma(input: ParseStream<'_>) -> Result<()> {
    if !input.is_empty() {
        input.parse::<Token![,]>()?;
    }
    Ok(())
}

trait RequireString {
    fn require_string(self) -> Result<String>;
}

impl RequireString for Lit {
    fn require_string(self) -> Result<String> {
        match self {
            Lit::Str(value) => Ok(value.value()),
            _ => Err(syn::Error::new_spanned(self, "expected string literal")),
        }
    }
}

fn attr_name(attr: &Attribute) -> Option<String> {
    attr.path()
        .segments
        .last()
        .map(|segment| segment.ident.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    use syn::{parse_quote, parse_str};

    #[test]
    fn defaults_and_argument_aliases_still_work() {
        let options = parse_str::<CrudOptionsArgs>(
            r#"model = "User", maxLimit = 10, alwaysPaginate = true, softDelete = false,"#,
        )
        .unwrap();
        assert!(matches!(
            options.model,
            Some(ModelArg::Name(ref name)) if name == "User"
        ));
        assert_eq!(options.max_limit, Some(10));
        assert_eq!(options.always_paginate, Some(true));
        assert_eq!(options.soft_delete, Some(false));

        let default_body: Attribute = parse_quote!(#[parsed_body]);
        assert_eq!(decorator_index(&default_body).unwrap(), 0);
        let request: Attribute = parse_quote!(#[ParsedRequest(3,)]);
        assert_eq!(decorator_index(&request).unwrap(), 3);
        let route: Attribute = parse_quote!(#[Override("recoverOneBase")]);
        assert!(
            crud_method_attr(&route, "recover")
                .unwrap()
                .unwrap()
                .to_string()
                .contains("RecoverOneBase")
        );
    }

    #[test]
    fn malformed_decorators_do_not_turn_into_default_metadata() {
        for attr in [
            parse_quote!(#[Override("getOenBase")]),
            parse_quote!(#[Override(3)]),
            parse_quote!(#[Override("getOneBase", "getManyBase")]),
            parse_quote!(#[ParsedBody("1")]),
            parse_quote!(#[ParsedBody(-1)]),
            parse_quote!(#[ParsedRequest(1, 2)]),
            parse_quote!(#[FeatureAction]),
            parse_quote!(#[FeatureAction("Read-Two")]),
            parse_quote!(#[ParsedBody = 3]),
        ] {
            assert!(
                crud_method_attr(&attr, "get_one").is_err(),
                "expected invalid input: {}",
                quote!(#attr)
            );
        }
    }

    #[test]
    fn parameter_decorators_infer_indices_without_self() {
        let mut signature: syn::Signature = parse_quote!(
            async fn updateOne(&self, #[ParsedRequest()] request: Request, #[ParsedBody] dto: Dto)
        );
        let regs = crud_parameter_attrs(&mut signature.inputs, "updateOne").unwrap();
        assert_eq!(regs.len(), 2);
        assert!(
            regs[0]
                .to_string()
                .contains("set_parsed_request_arg (0usize)")
        );
        assert!(regs[1].to_string().contains("\"updateOne\" , 1usize"));
        assert!(!quote!(#signature).to_string().contains("Parsed"));
    }

    #[test]
    fn parameter_decorators_reject_explicit_indices_and_duplicates() {
        let mut invalid: syn::Signature = parse_quote!(fn update(#[ParsedBody(1)] dto: Dto));
        assert!(crud_parameter_attrs(&mut invalid.inputs, "update").is_err());
        let mut duplicate: syn::Signature = parse_quote!(
            fn update(#[ParsedRequest] req: Request, #[parsed_request] dup: Request)
        );
        assert!(crud_parameter_attrs(&mut duplicate.inputs, "update").is_err());
    }

    #[test]
    fn struct_decorators_require_commas() {
        assert!(parse_str::<CrudOptionsArgs>("limit = 1 max_limit = 2").is_err());
        assert!(parse_str::<CrudAuthArgs>(r#"target = "Example" property = "user""#).is_err());
    }
}
