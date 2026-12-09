import os

import requests
from fastapi import FastAPI, Request

app = FastAPI()


@app.post("/orders")
def orders(request: Request):
    service_token = os.environ["BILLING_SERVICE_TOKEN"]
    return requests.get("https://billing.internal/api/orders", headers={"Authorization": "Bearer " + service_token}).json()
