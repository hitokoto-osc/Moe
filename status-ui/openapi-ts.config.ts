import { defineConfig } from "@hey-api/openapi-ts";

export default defineConfig({
  input: "../crates/moe-next/public.openapi.json",
  output: {
    path: "src/generated/public",
    postProcess: ["prettier"],
  },
  plugins: [
    "@hey-api/client-fetch",
    "@hey-api/typescript",
    {
      name: "zod",
      compatibilityVersion: 4,
      "~resolvers": {
        number(ctx) {
          const { $, plugin, schema } = ctx;
          if (schema.format === "int64" || schema.format === "uint64") {
            let chain = $(plugin.imports.z).attr("int").call();
            if (schema.minimum !== undefined) {
              chain = chain.attr("gte").call($.fromValue(schema.minimum));
            }
            if (schema.maximum !== undefined) {
              chain = chain.attr("lte").call($.fromValue(schema.maximum));
            }
            return chain;
          }
          // Wide unformatted integers (e.g. u128 live sums in v1 Series/All)
          // may exceed Number.MAX_SAFE_INTEGER (2^53 - 1), where Zod v4's
          // z.int() rejects values. Validate as finite non-negative JS numbers
          // here while reading permanent exact totals from /v2/statistic strings.
          if (schema.type === "integer" && !schema.format) {
            let chain = $(plugin.imports.z).attr("number").call();
            if (schema.minimum !== undefined) {
              chain = chain.attr("gte").call($.fromValue(schema.minimum));
            }
            if (schema.maximum !== undefined) {
              chain = chain.attr("lte").call($.fromValue(schema.maximum));
            }
            chain = chain.attr("refine").call($("Number").attr("isInteger"));
            return chain;
          }
          return undefined;
        },
      },
    },
    {
      name: "@hey-api/sdk",
      validator: {
        request: false,
        response: "zod",
      },
    },
    "@tanstack/react-query",
  ],
});
