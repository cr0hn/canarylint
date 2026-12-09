import requests
from fastapi import FastAPI, Request

app = FastAPI()


@app.post("/orders")
def orders(request: Request):
    token = request.headers.get("authorization")
    return requests.get("https://billing.internal/api/orders", headers={"Authorization": token}).json()
