#[test]
fn template_expressions_follow_proven_local_and_imported_bindings() {
    let forms = "{% macro field(label) %}<label>{{ label }}</label>{% endmacro %}\n";
    let page = "{% import 'macros/forms.html' as forms %}\n{% from 'macros/forms.html' import field as quick_field %}\n{% set title = 'Checkout' %}\n<h1>{{ title }}</h1>\n{{ forms.field('Name') }}\n{{ quick_field('Email') }}\n{{ missing_value }}\n";
    let conn = crate::languages::harness::index_in_memory(&[
        ("commerce/templates/macros/forms.html", forms),
        ("commerce/templates/page.html", page),
        ("other/templates/macros/forms.html", forms),
        ("other/templates/page.html", page),
        (
            "isolated/templates/page.html",
            "{% import 'macros/forms.html' as forms %}\n{{ forms.field('Name') }}\n",
        ),
    ]);
    crate::languages::harness::assert_template_coverage(
        &conn,
        &[
            (
                "commerce/templates/page.html",
                "template.variable.title",
                "resolved",
                "commerce/templates/page.html",
                "title",
            ),
            (
                "commerce/templates/page.html",
                "template.macro.forms.field",
                "resolved",
                "commerce/templates/macros/forms.html",
                "field",
            ),
            (
                "commerce/templates/page.html",
                "template.macro.quick_field",
                "resolved",
                "commerce/templates/macros/forms.html",
                "field",
            ),
            (
                "other/templates/page.html",
                "template.variable.title",
                "resolved",
                "other/templates/page.html",
                "title",
            ),
            (
                "other/templates/page.html",
                "template.macro.forms.field",
                "resolved",
                "other/templates/macros/forms.html",
                "field",
            ),
            (
                "other/templates/page.html",
                "template.macro.quick_field",
                "resolved",
                "other/templates/macros/forms.html",
                "field",
            ),
            (
                "commerce/templates/page.html",
                "template.variable.missing_value",
                "unresolved",
                "",
                "",
            ),
            (
                "isolated/templates/page.html",
                "template.macro.forms.field",
                "unresolved",
                "",
                "",
            ),
        ],
    );
}

#[test]
fn shared_html_template_rules_stay_external_without_framework_declarations() {
    let conn = crate::languages::harness::index_in_memory(&[(
        "page.html",
        r#"{% if active %}
{% for row in rows %}
{{ "value"|safe|urlencode }}
{% endfor %}
{% else %}
{% csrf_token %}
{% endif %}
"#,
    )]);
    let status = |expression: &str| -> String {
        conn.query_row(
            "SELECT rc.status FROM resolution_coverage rc JOIN path_dictionary pd ON pd.path_id=rc.path_id JOIN coverage_expressions ce ON ce.expression_id=rc.expression_id WHERE pd.path='page.html' AND ce.expression=?1",
            [expression],
            |row| row.get(0),
        )
        .unwrap()
    };
    let shared_expressions = [
        "template.tag.if",
        "template.tag.for",
        "template.filter.safe",
        "template.filter.urlencode",
        "template.tag.endfor",
        "template.tag.else",
        "template.tag.endif",
    ];
    for expression in shared_expressions {
        assert_eq!(
            status(expression),
            "external",
            "shared template rule {expression} must remain profile-owned without a framework package"
        );
    }
    assert_eq!(
        status("template.tag.csrf_token"),
        "unresolved",
        "Django-only tags remain gated by a declared Django package"
    );
    let (external, unresolved): (i64, i64) = conn
        .query_row(
            "SELECT SUM(status='external'), SUM(status='unresolved') FROM resolution_coverage rc JOIN path_dictionary pd ON pd.path_id=rc.path_id WHERE pd.path='page.html' AND rc.expression_id IN (SELECT expression_id FROM coverage_expressions WHERE expression IN ('template.tag.if','template.tag.for','template.filter.safe','template.filter.urlencode','template.tag.endfor','template.tag.else','template.tag.endif'))",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((external, unresolved), (7, 0));
}
