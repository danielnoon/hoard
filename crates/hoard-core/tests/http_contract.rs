//! Runs every HTTP contract case against the in-memory client and the reqwest client,
//! through the function the bindings export (docs/design/core.md, "The contract suite").

use std::sync::Arc;

use hoard_core::http::testing::{MemoryHttpClient, http_contract_cases, run_http_contract_case};
use hoard_core::http::{HttpClient, ReqwestHttpClient};

async fn run(case: &str, client: Arc<dyn HttpClient>) {
    if let Err(failure) = run_http_contract_case(case.to_owned(), client).await {
        panic!("{case}: {failure}");
    }
}

macro_rules! contract_tests {
    ($($case:ident),* $(,)?) => {
        mod memory {
            $(
                #[tokio::test]
                async fn $case() {
                    super::run(stringify!($case), std::sync::Arc::new(super::MemoryHttpClient::new())).await;
                }
            )*
        }

        mod reqwest {
            $(
                #[tokio::test]
                async fn $case() {
                    super::run(stringify!($case), std::sync::Arc::new(super::ReqwestHttpClient::new())).await;
                }
            )*
        }

        #[test]
        fn every_case_has_a_test() {
            let tested = [$(stringify!($case)),*];
            assert_eq!(http_contract_cases(), tested, "the tests here and the suite's cases differ");
        }
    };
}

contract_tests![
    status_is_a_response,
    request_arrives_as_given,
    open_request_arrives_as_given,
    every_method_arrives,
    head_response_has_no_body,
    empty_body_is_no_body,
    response_header_names_are_lower_case,
    compressed_response_arrives_decoded,
    unrequested_encoding_is_passed_through,
    large_bodies_arrive_whole,
    redirect_is_not_followed,
    connection_dropped_before_head_is_lost_and_not_retried,
    error_status_is_not_retried,
    send_times_out_waiting_for_head,
    send_limit_includes_the_body,
    open_times_out_waiting_for_head,
    slow_head_within_head_limit_opens,
    slow_body_within_limits_completes,
    quiet_body_times_out_after_idle,
    idle_counts_only_while_reading,
    open_returns_at_the_head,
    chunks_arrive_as_sent,
    chunked_body_ends_cleanly,
    sized_body_ends_cleanly,
    chunked_body_cut_short_is_connection_lost,
    sized_body_cut_short_is_connection_lost,
    send_cut_short_is_connection_lost,
    cancelling_send_waiting_for_head_closes,
    cancelling_send_while_body_arrives_closes,
    cancelling_open_waiting_for_head_closes,
    release_closes_an_unread_body,
    release_ends_a_waiting_read,
    release_twice_is_harmless,
    dropped_read_then_release_closes,
    refused_connection_is_connect,
    unresolvable_name_is_connect,
    malformed_url_is_unexpected,
];
