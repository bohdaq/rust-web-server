//! The discovery documents (RFC 7643 §5–7): `ServiceProviderConfig`,
//! `ResourceTypes` and `Schemas`, and the attribute names they declare.

use super::{Kind, GROUP_SCHEMA, LIST_SCHEMA, MAX_RESULTS, USER_SCHEMA};
use crate::service_discovery::json_lite::quote;

const RESOURCE_TYPE_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:ResourceType";
const SCHEMA_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:Schema";
const CONFIG_SCHEMA: &str = "urn:ietf:params:scim:schemas:core:2.0:ServiceProviderConfig";

/// User attributes and whether each is multi-valued.
const USER_ATTRS: &[(&str, bool)] = &[("userName", false), ("name", false), ("displayName", false), ("nickName", false), ("title", false), ("userType", false), ("preferredLanguage", false), ("locale", false), ("timezone", false), ("active", false), ("emails", true), ("externalId", false)];
const GROUP_ATTRS: &[(&str, bool)] = &[("displayName", false), ("members", true), ("externalId", false)];

/// The schema's spelling of attribute `name` (any case).
pub fn canonical(kind: Kind, name: &str) -> Option<&'static str> {
    multi_valued(kind).iter().map(|(n, _)| *n).find(|n| n.eq_ignore_ascii_case(name))
}

/// The attributes rws declares and whether each is multi-valued.
pub fn multi_valued(kind: Kind) -> &'static [(&'static str, bool)] {
    match kind {
        Kind::User => USER_ATTRS,
        Kind::Group => GROUP_ATTRS,
    }
}

/// An attribute definition (RFC 7643 §7).
struct Attr {
    name: &'static str,
    kind: &'static str,
    multi: bool,
    required: bool,
    mutability: &'static str,
    uniqueness: &'static str,
    case_exact: bool,
    subs: Vec<Attr>,
    reference_types: &'static [&'static str],
}

fn attr(name: &'static str, kind: &'static str) -> Attr {
    Attr { name, kind, multi: false, required: false, mutability: "readWrite", uniqueness: "none", case_exact: false, subs: Vec::new(), reference_types: &[] }
}

impl Attr {
    fn multi(mut self) -> Attr {
        self.multi = true;
        self
    }
    fn required(mut self) -> Attr {
        self.required = true;
        self
    }
    fn mutability(mut self, m: &'static str) -> Attr {
        self.mutability = m;
        self
    }
    fn subs(mut self, subs: Vec<Attr>) -> Attr {
        self.subs = subs;
        self
    }
    fn refs(mut self, types: &'static [&'static str]) -> Attr {
        self.reference_types = types;
        self
    }

    fn json(&self) -> String {
        let mut out = format!(
            r#"{{"name":{},"type":"{}","multiValued":{},"description":"","required":{},"caseExact":{},"mutability":"{}","returned":"default","uniqueness":"{}""#,
            quote(self.name),
            self.kind,
            self.multi,
            self.required,
            self.case_exact,
            self.mutability,
            self.uniqueness
        );
        if !self.reference_types.is_empty() {
            out.push_str(&format!(r#","referenceTypes":[{}]"#, self.reference_types.iter().map(|t| quote(t)).collect::<Vec<_>>().join(",")));
        }
        if !self.subs.is_empty() {
            out.push_str(&format!(r#","subAttributes":[{}]"#, self.subs.iter().map(Attr::json).collect::<Vec<_>>().join(",")));
        }
        out.push('}');
        out
    }
}

fn user_attrs() -> Vec<Attr> {
    let text = |name| attr(name, "string");
    vec![
        Attr { uniqueness: "server", ..text("userName").required() },
        attr("name", "complex").subs(vec![text("formatted"), text("familyName"), text("givenName"), text("middleName"), text("honorificPrefix"), text("honorificSuffix")]),
        text("displayName"),
        text("nickName"),
        text("title"),
        text("userType"),
        text("preferredLanguage"),
        text("locale"),
        text("timezone"),
        attr("active", "boolean"),
        attr("emails", "complex").multi().subs(vec![text("value"), text("display"), text("type"), attr("primary", "boolean")]),
        attr("groups", "complex").multi().mutability("readOnly").subs(vec![
            text("value").mutability("readOnly"),
            attr("$ref", "reference").mutability("readOnly").refs(&["Group"]),
            text("display").mutability("readOnly"),
            text("type").mutability("readOnly"),
        ]),
    ]
}

fn group_attrs() -> Vec<Attr> {
    vec![
        attr("displayName", "string").required(),
        attr("members", "complex").multi().subs(vec![
            attr("value", "string").mutability("immutable"),
            attr("$ref", "reference").mutability("immutable").refs(&["User", "Group"]),
            attr("display", "string").mutability("readOnly"),
            attr("type", "string").mutability("immutable"),
        ]),
    ]
}

fn meta(resource_type: &str, location: String) -> String {
    format!(r#""meta":{{"resourceType":"{resource_type}","location":{}}}"#, quote(&location))
}

/// `/ServiceProviderConfig`.
pub fn service_provider_config(base: &str) -> String {
    format!(
        r#"{{"schemas":["{CONFIG_SCHEMA}"],"documentationUri":"https://rws8.tech/proxy/admin/#scim-provisioning","patch":{{"supported":true}},"bulk":{{"supported":false,"maxOperations":0,"maxPayloadSize":0}},"filter":{{"supported":true,"maxResults":{MAX_RESULTS}}},"changePassword":{{"supported":false}},"sort":{{"supported":false}},"etag":{{"supported":false}},"authenticationSchemes":[{{"type":"oauthbearertoken","name":"OAuth Bearer Token","description":"The token in [admin] scim_token_env","primary":true}}],{}}}"#,
        meta("ServiceProviderConfig", format!("{base}/ServiceProviderConfig"))
    )
}

/// `/ResourceTypes`: User, then Group.
pub fn resource_types(base: &str) -> Vec<String> {
    [Kind::User, Kind::Group]
        .iter()
        .map(|kind| {
            format!(
                r#"{{"schemas":["{RESOURCE_TYPE_SCHEMA}"],"id":"{name}","name":"{name}","endpoint":"/{endpoint}","description":"{name}","schema":"{schema}","schemaExtensions":[],{}}}"#,
                meta("ResourceType", format!("{base}/ResourceTypes/{}", kind.name())),
                name = kind.name(),
                endpoint = kind.endpoint(),
                schema = kind.schema(),
            )
        })
        .collect()
}

/// `/Schemas`: User, then Group.
pub fn schemas(base: &str) -> Vec<String> {
    [(USER_SCHEMA, "User", user_attrs()), (GROUP_SCHEMA, "Group", group_attrs())]
        .iter()
        .map(|(id, name, attrs)| {
            format!(
                r#"{{"schemas":["{SCHEMA_SCHEMA}"],"id":"{id}","name":"{name}","description":"{name}","attributes":[{}],{}}}"#,
                attrs.iter().map(Attr::json).collect::<Vec<_>>().join(","),
                meta("Schema", format!("{base}/Schemas/{id}"))
            )
        })
        .collect()
}

/// A list response holding `resources` (already JSON).
pub fn list(resources: &[String]) -> String {
    format!(r#"{{"schemas":["{LIST_SCHEMA}"],"totalResults":{n},"startIndex":1,"itemsPerPage":{n},"Resources":[{}]}}"#, resources.join(","), n = resources.len())
}
