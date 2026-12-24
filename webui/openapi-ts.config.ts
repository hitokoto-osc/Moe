import { defineConfig } from "@hey-api/openapi-ts";

export default defineConfig({
  input: "../crates/moe-next/admin.openapi.json",
  output: {
    path: "src/generated/admin",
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
          if (ctx.schema.format !== "int64" && ctx.schema.format !== "uint64") {
            return undefined;
          }
          const { $, plugin, schema } = ctx;
          let chain = $(plugin.imports.z).attr("int").call();
          if (schema.minimum !== undefined) {
            chain = chain.attr("gte").call($.fromValue(schema.minimum));
          }
          if (schema.maximum !== undefined) {
            chain = chain.attr("lte").call($.fromValue(schema.maximum));
          }
          return chain;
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
